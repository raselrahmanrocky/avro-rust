//! Windows runtime for the low-level keyboard hook backend.
//!
//! A `WH_KEYBOARD_LL` hook receives every keyboard event before the focused
//! application sees it. The handler translates non-injected keys through the
//! same [`Session`] the TSF shell uses, injects the resulting edit with
//! `SendInput` (`VK_BACK` down/up pairs followed by `KEYEVENTF_UNICODE`
//! down/up pairs, all stamped with [`INJECTED_TAG`]), and swallows the
//! original key so the host never sees it twice.
//!
//! Arbitration follows [`crate::arbitration::decide`]: in auto mode the hook
//! yields whenever the focused process has the Avro TSF DLL loaded, and falls
//! back to the hook for windows where TSF is absent (elevated apps, consoles,
//! or a system without the TSF registration). Configured global hotkeys and
//! modified shortcuts are always passed through.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use avro_config::{AvroConfig, InputBackendMode};
use avro_core::dispatch::{KeyboardMode, PHONETIC_LAYOUT_ID};
use avro_core::layout::{Layout, LayoutId};
use avro_core::suggestion::MAX_CANDIDATES;
use avro_core::{Modifiers, OutputMode, Session, Suggestion, SuggestionOptions};
use smallvec::SmallVec;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    MonitorFromWindow,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, GetKeyboardState, INPUT, INPUT_0,
    INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput,
    ToUnicodeEx, VIRTUAL_KEY, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, FindWindowExW, GA_ROOT, GUITHREADINFO, GetAncestor, GetClassNameW,
    GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetSystemMetrics, GetWindowRect,
    GetWindowThreadProcessId, HHOOK, KBDLLHOOKSTRUCT, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetForegroundWindow, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use windows::core::{PCWSTR, w};

use crate::arbitration::{self, Decision, Environment};
use crate::candidates::{self, CardTheme};
use crate::key::{self, HookKey, INJECTED_TAG, KeyboardState};
use crate::plan::{Command, HookPlan, plan};
use crate::store::HookStore;

/// The TSF DLL module name as it appears in a process's module list.
const TSF_MODULE_NAME: &str = "avro_tsf.dll";

/// The TSF class id registered under `HKCU\Software\Classes\CLSID`.
const TSF_CLSID: &str = "{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}";

/// A screen-space caret or fallback position in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    /// Left edge.
    pub left: i32,
    /// Top edge.
    pub top: i32,
    /// Right edge.
    pub right: i32,
    /// Bottom edge.
    pub bottom: i32,
}

/// The candidate words on one card.
///
/// A single page lives inline in the card; longer multi-page lists spill to
/// the heap. The core enforces the [`MAX_CANDIDATES`] ceiling, so engines and
/// tests cannot grow the card without bound.
pub type CandidateItems = SmallVec<[String; candidates::PAGE_SIZE]>;

/// One candidate card the hook asks its host to draw.
#[derive(Debug, Clone)]
pub struct CandidateCard {
    /// The candidate words in display order.
    pub items: CandidateItems,
    /// The zero-based highlighted row.
    pub active: usize,
    /// The caret or fallback anchor in physical screen pixels.
    pub anchor: ScreenRect,
    /// The theme the user asked the card to be drawn in.
    pub theme: CardTheme,
}

impl CandidateCard {
    /// Builds a card from an iterator, bounded by the core's hard candidate
    /// ceiling. Extra items are ignored rather than growing the snapshot.
    #[must_use]
    pub fn from_items(
        items: impl IntoIterator<Item = String>,
        active: usize,
        anchor: ScreenRect,
        theme: CardTheme,
    ) -> Self {
        let items: CandidateItems = items.into_iter().take(MAX_CANDIDATES).collect();
        Self {
            items,
            active: active.min(MAX_CANDIDATES.saturating_sub(1)),
            anchor,
            theme,
        }
    }
}

/// The UI half of the hook's candidate popup.
///
/// `avro-hook` cannot draw its own window without depending on `avro-ui`, so
/// the shell installs a host here. The hook decides what is listed, what is
/// selected and what a commit writes; the host only paints the card and turns a
/// click or wheel into one of the [`candidate_host_selected`],
/// [`candidate_host_clicked`] or [`candidate_host_dismissed`] calls.
pub trait CandidateHost: Send + Sync {
    /// Shows `card` beside its anchor without taking keyboard focus.
    fn show(&self, card: CandidateCard);
    /// Moves the highlight to the whole-list row `index` and repaints.
    fn set_selected(&self, index: usize);
    /// Hides the card and releases its timers.
    fn hide(&self);
    /// Builds the window, fonts and first bitmap while nothing is showing, so
    /// the first suggestion does not pay for them on a keystroke.
    fn prewarm(&self) {}
    /// Reports that a real typing key was handled. The host uses this only as
    /// a lightweight heartbeat for its debounced working-set trim; it must not
    /// block or allocate.
    fn activity(&self) {}
    /// Reports that the engine finished a word (Enter, Space, punctuation or a
    /// candidate click). The host trims the working set asynchronously.
    fn word_committed(&self) {}
}

static HOST: OnceLock<Mutex<Option<Arc<dyn CandidateHost>>>> = OnceLock::new();

/// Installs the candidate popup host the hook shows its suggestions in.
///
/// The host is called on the hook's own (UI) thread. Replaces any previous
/// host, which is useful for tests and for a shell restarting its bar.
pub fn set_candidate_host(host: Arc<dyn CandidateHost>) {
    let lock = HOST.get_or_init(|| Mutex::new(None));
    *lock.lock().unwrap_or_else(|poison| poison.into_inner()) = Some(host);
}

fn candidate_host() -> Option<Arc<dyn CandidateHost>> {
    let lock = HOST.get()?;
    lock.lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

/// Reports a typing heartbeat without cloning the host's `Arc` on every key.
fn notify_candidate_activity() {
    let Some(lock) = HOST.get() else {
        return;
    };
    let guard = lock.lock().unwrap_or_else(|poison| poison.into_inner());
    if let Some(host) = guard.as_ref() {
        host.activity();
    }
}

/// Reports a word commit to the host without taking the hook runtime lock
/// again (callers already hold it).
fn notify_word_committed() {
    let Some(lock) = HOST.get() else {
        return;
    };
    let guard = lock.lock().unwrap_or_else(|poison| poison.into_inner());
    if let Some(host) = guard.as_ref() {
        host.word_committed();
    }
}

/// Reports a popup page flip or wheel notch: moves the highlight to `index`
/// without writing to the document.
pub fn candidate_host_selected(index: usize) {
    let Some(lock) = RUNTIME.get() else {
        return;
    };
    let mut guard = lock.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(runtime) = guard.as_mut() else {
        return;
    };
    let Some(suggestion) = runtime.suggestion.as_mut() else {
        return;
    };
    if index < suggestion.candidates().len() {
        suggestion.select(index);
        runtime.suggestion_moved = true;
    }
}

/// Commits the row `index` the user clicked in the popup.
pub fn candidate_host_clicked(index: usize) {
    let Some(lock) = RUNTIME.get() else {
        return;
    };
    let mut guard = lock.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(runtime) = guard.as_mut() else {
        return;
    };
    if runtime.suggestion.is_some() {
        runtime.restore_document_focus();
        let _ = runtime.commit_candidate(Some(index), "");
    }
}

/// Finishes the word and hides the card when the user clicks away or the
/// foreground window changes.
pub fn candidate_host_dismissed() {
    let Some(lock) = RUNTIME.get() else {
        return;
    };
    let mut guard = lock.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(runtime) = guard.as_mut() else {
        return;
    };
    runtime.finish_composition_and_hide();
}

struct Runtime {
    store: Arc<HookStore>,
    session: Session,
    swallow_up: Option<u32>,
    last_hwnd: isize,
    last_env: Environment,
    /// The rendered on-screen word of the composition in progress.
    displayed: String,
    /// The candidate list while the popup is showing.
    suggestion: Option<Suggestion>,
    /// Whether the user moved the highlight themselves; Space commits that row.
    suggestion_moved: bool,
}

fn mode_from_bangla(is_bangla: bool) -> KeyboardMode {
    if is_bangla {
        KeyboardMode::Bangla
    } else {
        KeyboardMode::SysDefault
    }
}

impl Runtime {
    fn new(store: Arc<HookStore>) -> Self {
        let mut session = Session::new(Layout::new(
            LayoutId::from(PHONETIC_LAYOUT_ID),
            "Avro Phonetic",
        ))
        .expect("the phonetic layout is always valid");
        store.apply_to(&mut session);
        session.set_keyboard_mode(mode_from_bangla(avro_ipc::keyboard_mode_or_bangla()));
        Self {
            store,
            session,
            swallow_up: None,
            last_hwnd: 0,
            last_env: Environment {
                tsf_supported: false,
                tsf_focused: false,
                hook_available: true,
            },
            displayed: String::new(),
            suggestion: None,
            suggestion_moved: false,
        }
    }

    fn reload_if_needed(&mut self) {
        if avro_ipc::changed_since(self.store.config_version()).is_some() {
            self.finish_composition_and_hide();
            self.store.reload();
            self.store.apply_to(&mut self.session);
        }
        let target = mode_from_bangla(avro_ipc::keyboard_mode_or_bangla());
        if self.session.keyboard_mode() != target {
            self.finish_composition_and_hide();
            self.session.set_keyboard_mode(target);
        }
    }

    fn environment(&mut self) -> Environment {
        // SAFETY: no arguments; returns the foreground window or null.
        let hwnd = unsafe { GetForegroundWindow() };
        let raw = hwnd.0 as isize;
        let env = if raw == self.last_hwnd && raw != 0 {
            self.last_env
        } else {
            if raw != self.last_hwnd && self.last_hwnd != 0 {
                self.finish_composition_and_hide();
            }
            let env = Environment {
                tsf_supported: tsf_registered(),
                tsf_focused: tsf_loaded_in_process(hwnd),
                hook_available: true,
            };
            self.last_hwnd = raw;
            self.last_env = env;
            env
        };
        // ANSI mode deactivates the TSF profile in favour of the native US
        // keyboard; the host may still have the DLL loaded, but the hook owns
        // the keys so they emit the layout's 8-bit ANSI output.
        if self.session.mode() == OutputMode::Ansi {
            return Environment {
                tsf_focused: false,
                ..env
            };
        }
        env
    }

    fn clear_candidates(&mut self) {
        let shown = self.suggestion.take().is_some();
        self.suggestion_moved = false;
        if shown {
            if let Some(host) = candidate_host() {
                host.hide();
            }
        }
    }

    fn finish_composition_and_hide(&mut self) {
        let had_composition = self.session.is_composing() || self.suggestion.is_some();
        if self.session.is_phonetic() {
            self.session.finish_word();
        } else {
            // A fixed layout keeps a word buffer for reordering even though it
            // writes straight to the document. Focus loss, a mode switch or a
            // shortcut must drop that buffer or the next key rewrites old text.
            self.session.reset();
        }
        self.displayed.clear();
        self.clear_candidates();
        if had_composition {
            notify_word_committed();
        }
    }

    fn move_in_list(&mut self, next: usize) {
        let Some(suggestion) = self.suggestion.as_mut() else {
            return;
        };
        if next >= suggestion.candidates().len() {
            return;
        }
        suggestion.select(next);
        self.suggestion_moved = true;
        // A fixed layout already wrote its word to the document; moving the
        // highlight only moves the card until Space, Enter or a click commits.
        if self.session.is_phonetic() {
            self.preview_selected();
        }
        if let Some(host) = candidate_host() {
            host.set_selected(next);
        }
    }

    fn preview_selected(&mut self) {
        let Some(text) = self
            .suggestion
            .as_ref()
            .and_then(|suggestion| suggestion.selected_text())
            .map(str::to_owned)
        else {
            return;
        };
        let target = rendered_word(&self.session, &text);
        if target != self.displayed {
            let hook_plan = HookPlan {
                backspaces: candidates::utf16_units(&self.displayed),
                units: target.encode_utf16().collect(),
                pass_to_host: false,
            };
            if hook_plan.replaces_text() {
                inject(&hook_plan.commands());
            }
            self.displayed = target;
        }
        self.session.adopt_preview(&text);
    }

    /// Returns foreground to the document that was being typed in before the
    /// popup click commits. A synthetic click can activate the layered popup
    /// even though it asks for `MA_NOACTIVATE`; without this the injected
    /// replacement lands in the popup and the document keeps the old word.
    fn restore_document_focus(&self) {
        if self.last_hwnd == 0 {
            return;
        }
        // SAFETY: `last_hwnd` is a window handle observed from
        // `GetForegroundWindow`; a stale handle fails harmlessly.
        let target = HWND(self.last_hwnd as *mut c_void);
        if unsafe { GetForegroundWindow() } != target {
            // SAFETY: no pointers; the process owns the foreground popup, so
            // Windows permits it to restore its own previous foreground window.
            let _ = unsafe { SetForegroundWindow(target) };
        }
    }

    fn commit_candidate(&mut self, index: Option<usize>, suffix: &str) -> bool {
        let Some(suggestion) = self.suggestion.as_mut() else {
            return false;
        };
        if let Some(index) = index {
            if index >= suggestion.candidates().len() {
                return false;
            }
            suggestion.select(index);
        }
        let Some(text) = suggestion.selected_text().map(str::to_owned) else {
            return false;
        };
        let keys = self
            .session
            .keys()
            .map(str::to_owned)
            .or_else(|| self.session.fixed_word().filter(|word| !word.is_empty()));
        let mut insert = rendered_word(&self.session, &text);
        insert.push_str(suffix);
        if insert != self.displayed {
            let hook_plan = HookPlan {
                backspaces: candidates::utf16_units(&self.displayed),
                units: insert.encode_utf16().collect(),
                pass_to_host: false,
            };
            if hook_plan.replaces_text() {
                inject(&hook_plan.commands());
            }
        }
        if let Some(keys) = keys
            && !keys.is_empty()
        {
            self.session.learn_for(&keys, &text);
        }
        self.session.reset();
        self.displayed.clear();
        self.clear_candidates();
        notify_word_committed();
        true
    }

    /// Drops the fixed-layout word buffer and candidate card after a plain
    /// Ctrl chord (`Ctrl+Backspace`). The document keeps the text the user
    /// already typed; only the engine's reorder buffer and the card forget it,
    /// so the next typed key starts a fresh word.
    fn reset_fixed_word(&mut self) {
        if !self.session.is_phonetic() {
            self.session.reset();
        }
        self.displayed.clear();
        self.clear_candidates();
    }

    fn refresh_candidates(&mut self, config: &AvroConfig) {
        // A real typing key reached the candidate path. The host uses this
        // allocation-free heartbeat to re-arm its 400 ms pause trimmer; it does
        // not queue a UI event per key.
        notify_candidate_activity();
        if !config.phonetic.show_suggestion_window
            || (self.session.is_phonetic() && !self.session.is_composing())
        {
            self.clear_candidates();
            return;
        }
        let suggestion = {
            let tables = self.store.tables();
            self.session.suggestion(&SuggestionOptions {
                // Several pages: the popup shows six rows a page and the
                // arrow keys scroll, so the list must exceed one page.
                limit: MAX_CANDIDATES,
                include_emoji: true,
                include_english: true,
                autocorrect: Some(tables.autocorrect()),
                picks: Some(tables.picks()),
                ..SuggestionOptions::default()
            })
        };
        let Some(mut suggestion) = suggestion.filter(|list| list.candidates().len() > 1) else {
            self.clear_candidates();
            return;
        };
        let mut moved = false;
        if let Some(previous) = self.suggestion.as_ref() {
            let same = previous.candidates().len() == suggestion.candidates().len()
                && previous
                    .candidates()
                    .iter()
                    .zip(suggestion.candidates())
                    .all(|(old, new)| old.text() == new.text());
            if same {
                suggestion.select(previous.selected());
                moved = self.suggestion_moved;
            }
        }
        let Some(anchor) = caret_rect() else {
            self.clear_candidates();
            return;
        };
        let items: CandidateItems = suggestion
            .candidates()
            .iter()
            .take(MAX_CANDIDATES)
            .map(|candidate| candidate.text().to_owned())
            .collect();
        let selected = suggestion.selected();
        self.suggestion = Some(suggestion);
        self.suggestion_moved = moved;
        if let Some(host) = candidate_host() {
            host.show(CandidateCard::from_items(
                items,
                selected,
                anchor,
                card_theme(config),
            ));
        }
    }

    fn handle_candidate_key(&mut self, vk: u32, modifiers: Modifiers) -> Option<HookOutcome> {
        let settings = self.session.phonetic_settings();
        let len = self
            .suggestion
            .as_ref()
            .map_or(0, |list| list.candidates().len());
        let current = self.suggestion.as_ref().map_or(0, |list| list.selected());
        if settings.arrow_navigation && (vk == candidates::VK_UP || vk == candidates::VK_DOWN) {
            let delta = if vk == candidates::VK_DOWN { 1 } else { -1 };
            let next = candidates::stepped(current, delta, len);
            self.move_in_list(next);
            self.swallow_up = Some(vk);
            return Some(HookOutcome::Swallow);
        }
        if settings.arrow_navigation && (vk == candidates::VK_PRIOR || vk == candidates::VK_NEXT) {
            let delta = if vk == candidates::VK_NEXT { 1 } else { -1 };
            let next = candidates::paged(current, delta, len, candidates::PAGE_SIZE);
            self.move_in_list(next);
            self.swallow_up = Some(vk);
            return Some(HookOutcome::Swallow);
        }
        if vk == candidates::VK_RETURN {
            if !settings.commit_on_enter {
                return None;
            }
            if self.commit_candidate(None, "") {
                return Some(HookOutcome::Pass);
            }
            return None;
        }
        if vk == candidates::VK_SPACE && self.suggestion_moved {
            if !settings.commit_on_space {
                return None;
            }
            if self.commit_candidate(None, " ") {
                self.swallow_up = Some(vk);
                return Some(HookOutcome::Swallow);
            }
            return None;
        }
        if settings.number_key_selection {
            if let Some(slot) = candidates::number_slot(vk, modifiers) {
                if let Some(row) = candidates::slot_row(current, slot, len, candidates::PAGE_SIZE) {
                    if self.commit_candidate(Some(row), "") {
                        self.swallow_up = Some(vk);
                        return Some(HookOutcome::Swallow);
                    }
                }
            }
        }
        None
    }

    fn handle(&mut self, hook_key: HookKey) -> HookOutcome {
        if hook_key.should_ignore() {
            return HookOutcome::Pass;
        }
        // A placeholder key (`0xE8`) has no key behind it: it is not text, a
        // caret move or a shortcut, so it must leave the word, the document and
        // the candidate card exactly as they were. Checked before the desktop
        // probe so the answer never depends on what is focused.
        if is_unassigned_key(hook_key.vk) {
            return HookOutcome::Pass;
        }
        // The desktop and its shell surfaces own no editable document. Letting
        // the hook translate a key there starts a composition with no caret
        // and leaves a candidate card at the screen origin.
        if is_windows_desktop_focused() {
            if hook_key.is_key_up() {
                self.swallow_up = None;
                return HookOutcome::Pass;
            }
            self.finish_composition_and_hide();
            return HookOutcome::Pass;
        }
        if hook_key.is_key_up() {
            if self.swallow_up == Some(hook_key.vk) {
                self.swallow_up = None;
                return HookOutcome::Swallow;
            }
            return HookOutcome::Pass;
        }
        self.reload_if_needed();

        // Modifier keys themselves always belong to the system: pressing
        // Shift or Ctrl must never be translated or swallowed.
        if is_modifier_key(hook_key.vk) {
            return HookOutcome::Pass;
        }
        let Some((bytes, state)) = read_keyboard() else {
            return HookOutcome::Pass;
        };
        self.handle_with_keyboard(hook_key, &bytes, state)
    }

    /// Processes a key-down with an already-read keyboard snapshot.
    ///
    /// Split from [`handle`](Self::handle) so tests can drive the exact
    /// modifier and shortcut decisions without a live keyboard.
    fn handle_with_keyboard(
        &mut self,
        hook_key: HookKey,
        bytes: &[u8; 256],
        state: KeyboardState,
    ) -> HookOutcome {
        let modifiers: Modifiers = state.into();
        let config = self.store.config();
        let plain = !modifiers.ctrl && !modifiers.alt && !modifiers.win;

        // A plain Ctrl chord (Ctrl held, Alt NOT held -- AltGr is Ctrl+Alt) is a
        // Windows/application shortcut: Ctrl+A/C/V/X/Z, Ctrl+Backspace and the
        // rest belong to the host. The hook must never translate one into text
        // or swallow it. Only Ctrl+Backspace also ends the fixed word state so
        // the next key starts a fresh word instead of rewriting old text; the
        // key itself still reaches the host so MS Word/Notepad delete the
        // previous word natively.
        if arbitration::is_plain_ctrl_chord(modifiers) {
            if self.session.is_phonetic() {
                // The phonetic engine commits its open composition on a
                // modified shortcut, then the key goes to the host as before.
                self.finish_composition_and_hide();
            } else {
                // A fixed layout typed its word straight into the document.
                // Ending the word state and card keeps the next key from
                // rewriting text the host has already accepted; the shortcut
                // itself passes through untouched.
                self.reset_fixed_word();
            }
            return HookOutcome::Pass;
        }

        // Hotkeys and shell shortcuts are never translated, regardless of the
        // backend mode: the Top Bar owns configured hotkeys through its hook.
        // AltGr arrives as Ctrl+Alt and is layout text, not a shortcut; only a
        // configured Ctrl+Alt hotkey (Ctrl+Alt+V/B) stays with the shell.
        let altgr = modifiers.ctrl && modifiers.alt && !modifiers.win;
        if arbitration::global_hotkey_claims(&config, hook_key.vk, &modifiers)
            || (arbitration::is_modified_shortcut(modifiers) && !altgr)
        {
            self.finish_composition_and_hide();
            return HookOutcome::Pass;
        }

        // ANSI output is served only by the hook: the Bangla TSF profile is
        // deactivated in favour of the native US keyboard, so even a forced
        // TSF backend must hand ANSI keys to the hook.
        let mode = if self.session.mode() == OutputMode::Ansi {
            InputBackendMode::ForceLowLevelHook
        } else {
            config.general.input_backend_mode
        };
        let env = self.environment();
        if arbitration::decide(mode, &env) != Decision::HandleInHook {
            self.finish_composition_and_hide();
            return HookOutcome::Pass;
        }

        if !self.session.keyboard_mode().is_bangla() {
            self.finish_composition_and_hide();
            return HookOutcome::Pass;
        }

        if plain
            && hook_key.vk == candidates::VK_ESCAPE
            && (self.suggestion.is_some() || self.session.is_composing())
        {
            let phonetic = self.session.is_phonetic();
            self.session.reset();
            self.displayed.clear();
            self.clear_candidates();
            if !phonetic {
                // In a fixed layout Escape closes the card and cancels the
                // word state, but the key still belongs to the host.
                return HookOutcome::Pass;
            }
            self.swallow_up = Some(hook_key.vk);
            return HookOutcome::Swallow;
        }

        if plain && self.suggestion.is_some() {
            if let Some(outcome) = self.handle_candidate_key(hook_key.vk, modifiers) {
                return outcome;
            }
        }

        // Fixed layouts write straight to the document. Navigation and control
        // keys must never be swallowed there: end the word in memory and let
        // the host perform the caret move, Tab, Delete or Escape itself.
        if !self.session.is_phonetic() && is_fixed_passthrough_key(hook_key.vk) {
            let event = key::event(hook_key, None, modifiers);
            let _ = self.session.key(event);
            if self
                .session
                .fixed_word()
                .is_some_and(|word| !word.is_empty())
            {
                self.session.reset();
            }
            self.displayed.clear();
            self.clear_candidates();
            return HookOutcome::Pass;
        }

        let produced = produced_char(hook_key.vk, hook_key.scan, bytes);
        let event = key::event(hook_key, produced, modifiers);
        let was_composing = self.session.is_composing();
        let was_fixed_word = !self.session.is_phonetic()
            && self
                .session
                .fixed_word()
                .is_some_and(|word| !word.is_empty());
        let edit = self.session.key(event);
        let hook_plan = plan(&edit);
        if self.session.is_composing() {
            candidates::apply_display_edit(&mut self.displayed, &edit);
        } else if !self.session.is_phonetic() {
            // A fixed layout writes straight to the document, so the displayed
            // word is the engine buffer after the edit rather than a composition.
            self.displayed = self
                .session
                .fixed_word()
                .filter(|word| !word.is_empty())
                .map(|word| rendered_word(&self.session, &word))
                .unwrap_or_default();
        } else {
            self.displayed.clear();
        }
        if hook_plan.replaces_text() {
            inject(&hook_plan.commands());
        }
        if self.session.is_composing() || !self.session.is_phonetic() {
            self.refresh_candidates(&config);
            if was_fixed_word && self.session.fixed_word().is_none_or(|word| word.is_empty()) {
                notify_word_committed();
            }
        } else {
            self.clear_candidates();
            if was_composing {
                notify_word_committed();
            }
        }
        if hook_plan.pass_to_host {
            HookOutcome::Pass
        } else {
            self.swallow_up = Some(hook_key.vk);
            HookOutcome::Swallow
        }
    }
}

fn rendered_word(session: &Session, text: &str) -> String {
    session.render_output(text)
}

fn card_theme(config: &AvroConfig) -> CardTheme {
    match config.interface.candidate_theme {
        avro_config::CandidateTheme::Auto => CardTheme::Auto,
        avro_config::CandidateTheme::Light => CardTheme::Light,
        avro_config::CandidateTheme::Dark => CardTheme::Dark,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HookOutcome {
    Pass,
    Swallow,
}

static RUNTIME: OnceLock<Mutex<Option<Runtime>>> = OnceLock::new();

/// An installed low-level keyboard hook; unhooks on drop.
pub struct HookHandle {
    hook: HHOOK,
}

/// The dedicated hook-engine thread.
///
/// Dropping this handle posts `WM_QUIT` to the engine's own message queue and
/// joins it. The hook is uninstalled on the engine thread before it exits, so
/// no UI/Slint resource is ever touched from the hook callback.
pub struct HookThread {
    thread_id: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl HookThread {
    /// Whether the engine thread is still running.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.join.as_ref().is_some_and(|join| !join.is_finished())
    }

    /// The Win32 thread id of the hook engine.
    #[must_use]
    pub fn thread_id(&self) -> u32 {
        self.thread_id
    }

    /// Stops the engine and waits for it to uninstall the hook.
    pub fn shutdown(mut self) {
        self.stop_and_join();
    }

    fn stop_and_join(&mut self) {
        if self.thread_id != 0 {
            // SAFETY: the thread published its id only after creating its
            // message queue, and keeps pumping until this WM_QUIT arrives.
            let _ = thread_pump::post_quit(self.thread_id);
            self.thread_id = 0;
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for HookThread {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

/// Raw Win32 message pump for the engine thread.
///
/// `WH_KEYBOARD_LL` callbacks are delivered when the installing thread pumps
/// messages. This is deliberately a tiny, allocation-free loop independent of
/// Slint's event loop.
mod thread_pump {
    use std::mem::zeroed;

    #[repr(C)]
    struct Message {
        hwnd: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        x: i32,
        y: i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn PeekMessageW(message: *mut Message, hwnd: isize, min: u32, max: u32, remove: u32)
        -> i32;
        fn GetMessageW(message: *mut Message, hwnd: isize, min: u32, max: u32) -> i32;
        fn TranslateMessage(message: *const Message) -> i32;
        fn DispatchMessageW(message: *const Message) -> isize;
        fn PostThreadMessageW(thread: u32, message: u32, wparam: usize, lparam: isize) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    pub(super) fn create_queue() {
        let mut message = unsafe { zeroed::<Message>() };
        // PM_NOREMOVE = 0: asking for it forces this thread's message queue to
        // exist before its id is published to the spawning thread.
        // SAFETY: `message` is valid writable storage for the call.
        unsafe {
            let _ = PeekMessageW(&raw mut message, 0, 0, 0, 0);
        }
    }

    pub(super) fn current_thread_id() -> u32 {
        // SAFETY: no preconditions.
        unsafe { GetCurrentThreadId() }
    }

    /// Pumps messages until `WM_QUIT` or a message-loop error.
    pub(super) fn run_until_quit() {
        let mut message = unsafe { zeroed::<Message>() };
        loop {
            // SAFETY: `message` is valid out-storage and this is the installing
            // thread, so the low-level hook callback can run inside this call.
            let result = unsafe { GetMessageW(&raw mut message, 0, 0, 0) };
            if result <= 0 {
                break;
            }
            // SAFETY: the message came from GetMessageW and is dispatched on
            // the same thread.
            unsafe {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }
    }

    pub(super) fn post_quit(thread: u32) -> bool {
        const WM_QUIT: u32 = 0x0012;
        // SAFETY: `thread` is the engine's live thread id with a message queue.
        unsafe { PostThreadMessageW(thread, WM_QUIT, 0, 0) != 0 }
    }
}

impl Drop for HookHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from SetWindowsHookExW and is removed once.
        unsafe {
            let _ = UnhookWindowsHookEx(self.hook);
        }
        if let Some(lock) = RUNTIME.get()
            && let Ok(mut guard) = lock.lock()
        {
            *guard = None;
        }
    }
}

/// Loads the profile configuration and installs the low-level keyboard hook.
///
/// Must be called on a thread that pumps messages (the Slint event loop is
/// such a thread for the Top Bar host); `WH_KEYBOARD_LL` callbacks are
/// delivered through that thread's message queue.
pub fn install() -> Option<HookHandle> {
    let store = Arc::new(HookStore::default());
    store.reload();
    install_with(store)
}

/// Installs the hook with an explicit store, which tests and embedders use.
pub fn install_with(store: Arc<HookStore>) -> Option<HookHandle> {
    let lock = RUNTIME.get_or_init(|| Mutex::new(None));
    {
        let mut guard = lock.lock().unwrap_or_else(|poison| poison.into_inner());
        *guard = Some(Runtime::new(store));
    }
    // SAFETY: the module handle is the current executable, which contains the
    // hook procedure; the hook is global (`dwthreadid == 0`).
    let module = unsafe { GetModuleHandleW(None) }.ok();
    let hinstance = module.map(|handle| windows::Win32::Foundation::HINSTANCE(handle.0));
    // SAFETY: a valid hook procedure pointer and module handle.
    let hook = match unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hinstance, 0) }
    {
        Ok(hook) => hook,
        Err(_) => {
            let mut guard = lock.lock().unwrap_or_else(|poison| poison.into_inner());
            *guard = None;
            return None;
        }
    };
    Some(HookHandle { hook })
}

/// Starts the typing engine on its own named thread with its own message loop.
///
/// The thread loads the configuration, creates the `avro_core::Session`,
/// installs `WH_KEYBOARD_LL`, and pumps `GetMessageW` until the returned
/// [`HookThread`] is dropped. It has no Slint/winit dependency: the hook
/// callback only translates keys and posts small candidate snapshots into the
/// UI bridge.
///
/// Returns `None` when the thread or hook could not be created. The hook code
/// must have had [`set_candidate_host`] called on the UI thread first.
pub fn spawn() -> Option<HookThread> {
    let store = Arc::new(HookStore::default());
    store.reload();
    spawn_with(store)
}

/// [`spawn`] with an explicit store for embedders and tests.
pub fn spawn_with(store: Arc<HookStore>) -> Option<HookThread> {
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<u32>(1);
    let join = std::thread::Builder::new()
        .name(String::from("avro-typing-hook"))
        .spawn(move || {
            thread_pump::create_queue();
            let installed = install_with(store);
            let thread_id = thread_pump::current_thread_id();
            if installed.is_none() {
                let _ = ready_tx.send(0);
                return;
            }
            let _ = ready_tx.send(thread_id);
            // The only loop on this thread: no UI callbacks, no rendering.
            thread_pump::run_until_quit();
            // Dropping on the installing thread unhooks and clears RUNTIME.
            drop(installed);
        })
        .ok()?;
    let thread_id = ready_rx.recv_timeout(Duration::from_secs(2)).unwrap_or(0);
    if thread_id == 0 {
        let _ = join.join();
        return None;
    }
    Some(HookThread {
        thread_id,
        join: Some(join),
    })
}

/// The `WH_KEYBOARD_LL` callback installed by [`install`].
unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 {
        // SAFETY: forwarding an unprocessed callback as required by the API.
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    match handle_message(wparam.0 as u32, lparam) {
        // Returning a non-zero value stops the event from reaching further
        // hooks and the focused application.
        HookOutcome::Swallow => LRESULT(1),
        // SAFETY: forwarding the event to the remaining hook chain.
        HookOutcome::Pass => unsafe { CallNextHookEx(None, code, wparam, lparam) },
    }
}

fn handle_message(message: u32, lparam: LPARAM) -> HookOutcome {
    if !matches!(message, WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP) {
        return HookOutcome::Pass;
    }
    if lparam.0 == 0 {
        return HookOutcome::Pass;
    }
    // SAFETY: Windows passes a readable KBDLLHOOKSTRUCT in lparam for
    // keyboard hook callbacks.
    let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    let hook_key = HookKey {
        vk: info.vkCode,
        scan: info.scanCode,
        flags: info.flags.0,
        extra_info: info.dwExtraInfo,
    };
    // Check the ignored flags before taking the runtime lock: SendInput runs
    // while the lock is held, and ignoring its events here prevents a nested
    // callback from waiting on the same lock.
    if hook_key.should_ignore() {
        return HookOutcome::Pass;
    }
    let Some(lock) = RUNTIME.get() else {
        return HookOutcome::Pass;
    };
    let mut guard = lock.lock().unwrap_or_else(|poison| poison.into_inner());
    let Some(runtime) = guard.as_mut() else {
        return HookOutcome::Pass;
    };
    runtime.handle(hook_key)
}

fn is_modifier_key(vk: u32) -> bool {
    matches!(
        vk,
        0x10 // Shift
            | 0x11 // Control
            | 0x12 // Alt
            | 0x14 // Caps Lock
            | 0x5B // Left Windows
            | 0x5C // Right Windows
            | 0xA0..=0xA5 // left/right Shift, Control, Alt
    )
}

/// Whether a virtual key is unassigned and must not disturb a fixed word.
fn is_unassigned_key(vk: u32) -> bool {
    matches!(vk, 0x00 | 0xE8)
}

/// Whether a fixed-layout host key must pass through without becoming text.
fn is_fixed_passthrough_key(vk: u32) -> bool {
    matches!(
        vk,
        0x09 // Tab
            | 0x1B // Escape
            | 0x21
            ..=0x28 // PageUp, PageDown, End, Home, arrows
            | 0x2D // Insert
            | 0x2E // Delete
    )
}

/// The class name of a live window, if Windows answers one.
fn window_class(hwnd: HWND) -> Option<String> {
    if hwnd.0.is_null() {
        return None;
    }
    let mut buffer = [0_u16; 64];
    // SAFETY: the buffer is 64 wide and the handle may be null.
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
    let length = usize::try_from(length).ok()?;
    (length > 0).then(|| String::from_utf16_lossy(&buffer[..length]))
}

/// Whether a window class names the taskbar.
fn is_taskbar_class(class: &str) -> bool {
    matches!(class, "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// Whether a desktop top-level window (`Progman`/`WorkerW`) hosts the desktop
/// view (`SHELLDLL_DefView`) or its icon list (`SysListView32`).
fn contains_desktop_view(hwnd: HWND) -> bool {
    // SAFETY: `hwnd` is live and both class names are NUL-terminated literals.
    let defview = unsafe { FindWindowExW(Some(hwnd), None, w!("SHELLDLL_DefView"), None) };
    if defview.is_ok_and(|child| !child.0.is_null()) {
        return true;
    }
    // SAFETY: as above.
    let list = unsafe { FindWindowExW(Some(hwnd), None, w!("SysListView32"), None) };
    list.is_ok_and(|child| !child.0.is_null())
}

/// Whether `hwnd` is the Windows desktop or taskbar rather than a text control.
fn is_desktop_shell_window(hwnd: HWND) -> bool {
    let Some(class) = window_class(hwnd) else {
        return false;
    };
    if is_taskbar_class(&class) {
        return true;
    }
    if matches!(class.as_str(), "Progman" | "WorkerW") {
        return contains_desktop_view(hwnd);
    }
    if matches!(class.as_str(), "SHELLDLL_DefView" | "SysListView32") {
        // SAFETY: `hwnd` is a live window handle from the focused thread.
        let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
        return window_class(root)
            .is_some_and(|root| matches!(root.as_str(), "Progman" | "WorkerW"));
    }
    false
}

/// Whether the foreground thread is focused on the Windows desktop or another
/// non-editable shell surface.
///
/// The focused control wins over the foreground window so a desktop icon being
/// renamed (an `Edit` child of the desktop list view) and the taskbar search
/// box keep working.
fn is_windows_desktop_focused() -> bool {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..GUITHREADINFO::default()
    };
    // SAFETY: the structure is writable and its size field is set.
    if unsafe { GetGUIThreadInfo(0, &mut info) }.is_ok() && !info.hwndFocus.0.is_null() {
        return is_desktop_shell_window(info.hwndFocus);
    }
    // SAFETY: no arguments; a null result is handled below.
    let foreground = unsafe { GetForegroundWindow() };
    is_desktop_shell_window(foreground)
}

/// The mouse pointer offset below itself, as the last-resort anchor when no
/// caret or usable foreground window exists.
const MOUSE_FALLBACK_OFFSET_Y: i32 = 20;
/// The logical-pixel offset from a foreground window's top-left corner where
/// the fallback anchor sits, so custom-rendered apps still keep the card near
/// the active window instead of a screen corner.
const FOREGROUND_ANCHOR_OFFSET_X: i32 = 12;
/// The vertical logical-pixel offset of the foreground-window fallback anchor.
const FOREGROUND_ANCHOR_OFFSET_Y: i32 = 40;

/// The foreground window, or a null handle when Windows has none.
fn foreground_window() -> HWND {
    // SAFETY: no arguments; returns the foreground window or null.
    unsafe { GetForegroundWindow() }
}

fn rect_to_screen(rect: RECT) -> ScreenRect {
    ScreenRect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

/// The visible frame of `hwnd` in physical screen pixels, preferring DWM's
/// extended frame bounds and falling back to `GetWindowRect`.
fn window_bounds(hwnd: HWND) -> Option<ScreenRect> {
    if hwnd.0.is_null() {
        return None;
    }
    let mut rect = RECT::default();
    // SAFETY: `hwnd` is a live window handle and `rect` is writable.
    let dwm = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            std::ptr::from_mut(&mut rect).cast::<c_void>(),
            size_of::<RECT>() as u32,
        )
    };
    if dwm.is_ok() && rect.right > rect.left && rect.bottom > rect.top {
        return Some(rect_to_screen(rect));
    }
    let mut rect = RECT::default();
    // SAFETY: `hwnd` is live and `rect` is writable.
    (unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok()
        && rect.right > rect.left
        && rect.bottom > rect.top)
        .then(|| rect_to_screen(rect))
}

/// The DPI scale of a live window, where `1.0` is 96 DPI.
fn dpi_scale(hwnd: HWND) -> f32 {
    if hwnd.0.is_null() {
        return 1.0;
    }
    // SAFETY: `hwnd` is live; zero means no DPI was available.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

/// The top-left fallback anchor for a foreground window, DPI-adjusted.
fn foreground_anchor(foreground: HWND, bounds: Option<&ScreenRect>) -> Option<ScreenRect> {
    let bounds = bounds.copied().or_else(|| window_bounds(foreground))?;
    Some(foreground_anchor_from(&bounds, dpi_scale(foreground)))
}

fn foreground_anchor_from(bounds: &ScreenRect, scale: f32) -> ScreenRect {
    let x = bounds.left + (FOREGROUND_ANCHOR_OFFSET_X as f32 * scale).round() as i32;
    let y = bounds.top + (FOREGROUND_ANCHOR_OFFSET_Y as f32 * scale).round() as i32;
    ScreenRect {
        left: x,
        top: y,
        right: x,
        bottom: y,
    }
}

fn anchor_in_bounds(rect: &ScreenRect, bounds: &ScreenRect) -> bool {
    rect.left >= bounds.left
        && rect.right <= bounds.right
        && rect.top >= bounds.top
        && rect.bottom <= bounds.bottom
}

fn mouse_anchor() -> Option<ScreenRect> {
    let mut point = POINT::default();
    // SAFETY: the out pointer names a live POINT.
    if unsafe { GetCursorPos(&mut point) }.is_err() {
        return None;
    }
    let anchor = ScreenRect {
        left: point.x,
        top: point.y + MOUSE_FALLBACK_OFFSET_Y,
        right: point.x,
        bottom: point.y + MOUSE_FALLBACK_OFFSET_Y,
    };
    let work = work_area(HWND::default(), &anchor);
    if work.right > work.left && work.bottom > work.top {
        let x = anchor.left.clamp(work.left, work.right - 1);
        let y = anchor.top.clamp(work.top, work.bottom - 1);
        Some(ScreenRect {
            left: x,
            top: y,
            right: x,
            bottom: y,
        })
    } else {
        Some(anchor)
    }
}

/// The work area of the monitor `window` is on, falling back to the monitor
/// nearest `anchor` when there is no window.
fn work_area(window: HWND, anchor: &ScreenRect) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: handles and points are values and the info structure is writable.
    let monitor = if !window.0.is_null() {
        unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) }
    } else {
        let point = POINT {
            x: anchor.left,
            y: anchor.bottom,
        };
        unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) }
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        info.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        }
    }
}

/// The virtual screen rectangle Windows reports, in physical pixels.
fn virtual_screen() -> RECT {
    // SAFETY: metric queries have no preconditions.
    let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    // SAFETY: as above.
    let top = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    // SAFETY: as above.
    let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    // SAFETY: as above.
    let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

/// Whether `rect` is a real caret rectangle rather than an empty or off-screen
/// default.
fn valid_caret(rect: &ScreenRect) -> bool {
    if rect.right < rect.left || rect.bottom < rect.top {
        return false;
    }
    if rect.right == rect.left && rect.bottom == rect.top {
        return false;
    }
    let screen = virtual_screen();
    if screen.right <= screen.left || screen.bottom <= screen.top {
        return true;
    }
    rect.left >= screen.left
        && rect.left < screen.right
        && rect.top >= screen.top
        && rect.top < screen.bottom
        && rect.bottom >= screen.top
        && rect.bottom <= screen.bottom
}

/// Whether `rect` is a non-empty caret inside the foreground window, or inside
/// a valid monitor work area when no foreground bounds are available.
fn valid_caret_in(rect: &ScreenRect, bounds: Option<&ScreenRect>) -> bool {
    if !valid_caret(rect) {
        return false;
    }
    match bounds {
        Some(bounds) => anchor_in_bounds(rect, bounds),
        None => {
            let work = work_area(HWND::default(), rect);
            if work.right > work.left && work.bottom > work.top {
                anchor_in_bounds(rect, &rect_to_screen(work))
            } else {
                true
            }
        }
    }
}

/// The caret rectangle for placing a candidate window, with graceful
/// fallbacks.
///
/// The priority is the focused thread's caret through `GetGUIThreadInfo` when
/// it lies inside the foreground window, the foreground window's DPI-adjusted
/// top-left corner for custom-rendered apps that expose no caret at all, and
/// finally the mouse pointer offset below the cursor. A caret that reports the
/// zero rectangle or a position outside the active window is rejected, so the
/// card never defaults to a screen corner.
#[must_use]
pub fn caret_rect() -> Option<ScreenRect> {
    let foreground = foreground_window();
    let bounds = window_bounds(foreground);
    if let Some(rect) = thread_caret(bounds.as_ref()) {
        return Some(rect);
    }
    if let Some(anchor) = foreground_anchor(foreground, bounds.as_ref()) {
        return Some(anchor);
    }
    mouse_anchor()
}

fn thread_caret(bounds: Option<&ScreenRect>) -> Option<ScreenRect> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..GUITHREADINFO::default()
    };
    // SAFETY: the structure is writable and its cbSize is set.
    if unsafe { GetGUIThreadInfo(0, &mut info) }.is_err() {
        return None;
    }
    if info.hwndCaret.0.is_null()
        || info.rcCaret.right <= info.rcCaret.left
        || info.rcCaret.bottom < info.rcCaret.top
    {
        return None;
    }
    let mut origin = POINT {
        x: info.rcCaret.left,
        y: info.rcCaret.top,
    };
    // SAFETY: the caret window is live and the point is writable.
    if !unsafe { ClientToScreen(info.hwndCaret, &mut origin) }.as_bool() {
        return None;
    }
    let rect = ScreenRect {
        left: origin.x,
        top: origin.y,
        right: origin.x + (info.rcCaret.right - info.rcCaret.left),
        bottom: origin.y + (info.rcCaret.bottom - info.rcCaret.top),
    };
    valid_caret_in(&rect, bounds).then_some(rect)
}

/// Whether the Avro TSF class is registered for the current user.
fn tsf_registered() -> bool {
    let key = format!("Software\\Classes\\CLSID\\{TSF_CLSID}\\InprocServer32");
    let wide: Vec<u16> = key.encode_utf16().chain(std::iter::once(0)).collect();
    let mut opened = HKEY::default();
    // SAFETY: the subkey is NUL-terminated and the out handle is writable.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide.as_ptr()),
            Some(0),
            KEY_READ,
            &mut opened,
        )
    };
    if status.is_ok() {
        // SAFETY: the key was opened by the call above.
        let _ = unsafe { RegCloseKey(opened) };
        true
    } else {
        false
    }
}

/// Whether the Avro TSF DLL is loaded in the process owning `hwnd`.
///
/// TSF injects the text service into every process that can host it. Checking
/// the foreground process's module list is a robust approximation of "this
/// window is served by our TSF": an elevated window or a console without the
/// DLL is exactly the case that needs the hook fallback. Access denied or a
/// failed snapshot reads as `false`, so the hook takes over safely.
fn tsf_loaded_in_process(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    let mut pid = 0_u32;
    // SAFETY: the out pointer is valid and the window handle may be null.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return false;
    }
    // SAFETY: opening a process only queries its modules; failures fall back.
    let process =
        match unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) } {
            Ok(process) => process,
            Err(_) => return false,
        };
    let found = module_loaded(pid);
    // SAFETY: the process handle came from OpenProcess.
    let _ = unsafe { CloseHandle(process) };
    found
}

fn module_loaded(pid: u32) -> bool {
    // SAFETY: TH32CS_SNAPMODULE with a live pid returns a snapshot handle.
    let snapshot = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pid) } {
        Ok(snapshot) => snapshot,
        Err(_) => return false,
    };
    let mut found = false;
    let mut entry = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..MODULEENTRY32W::default()
    };
    // SAFETY: the entry is writable and its dwSize is set.
    if unsafe { Module32FirstW(snapshot, &mut entry) }.is_ok() {
        loop {
            let len = entry
                .szModule
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(entry.szModule.len());
            let name = String::from_utf16_lossy(&entry.szModule[..len]);
            if name.eq_ignore_ascii_case(TSF_MODULE_NAME) {
                found = true;
                break;
            }
            // SAFETY: the same writable entry is reused for the next module.
            if unsafe { Module32NextW(snapshot, &mut entry) }.is_err() {
                break;
            }
        }
    }
    // SAFETY: the snapshot handle came from CreateToolhelp32Snapshot.
    let _ = unsafe { CloseHandle(snapshot) };
    found
}

fn down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: reading a virtual key's state has no preconditions.
    let state = unsafe { GetAsyncKeyState(i32::from(vk.0)) };
    (state as u16 & 0x8000) != 0
}

fn read_keyboard() -> Option<([u8; 256], KeyboardState)> {
    let mut bytes = [0_u8; 256];
    // SAFETY: the array has the documented 256-byte length.
    unsafe { GetKeyboardState(&mut bytes) }.ok()?;
    // The hook runs before the key is dispatched, so the queued state can lag
    // the physical modifiers; GetAsyncKeyState reads the live key state.
    let shift = down(VK_SHIFT);
    let ctrl = down(VK_CONTROL);
    let alt = down(VK_MENU);
    let win = down(VK_LWIN) || down(VK_RWIN);
    // SAFETY: reading the toggle state of Caps Lock.
    let caps_lock = unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 0x01 != 0;
    // Keep the byte array consistent with the live state for ToUnicodeEx,
    // including the left/right variants some keyboard layouts inspect.
    let set = |bytes: &mut [u8; 256], index: usize, on: bool| {
        if on {
            bytes[index] = 0x80;
        } else {
            bytes[index] = 0;
        }
    };
    set(&mut bytes, VK_SHIFT.0 as usize, shift);
    set(&mut bytes, 0xA0, shift); // VK_LSHIFT
    set(&mut bytes, 0xA1, shift); // VK_RSHIFT
    set(&mut bytes, VK_CONTROL.0 as usize, ctrl);
    set(&mut bytes, 0xA2, ctrl); // VK_LCONTROL
    set(&mut bytes, 0xA3, ctrl); // VK_RCONTROL
    set(&mut bytes, VK_MENU.0 as usize, alt);
    set(&mut bytes, 0xA4, alt); // VK_LMENU
    set(&mut bytes, 0xA5, alt); // VK_RMENU
    bytes[VK_CAPITAL.0 as usize] = if caps_lock { 0x01 } else { 0 };
    Some((
        bytes,
        KeyboardState {
            shift,
            ctrl,
            alt,
            win,
            caps_lock,
        },
    ))
}

fn produced_char(vk: u32, scan: u32, bytes: &[u8; 256]) -> Option<char> {
    // SAFETY: zero asks for the calling thread's keyboard layout.
    let layout = unsafe { GetKeyboardLayout(0) };
    let mut buffer = [0_u16; 8];
    // SAFETY: the state array is 256 bytes and the buffer is writable.
    let count = unsafe { ToUnicodeEx(vk, scan, bytes, &mut buffer, 0, Some(layout)) };
    if count < 0 {
        // A dead key: flush its accent with Space, then press it again so the
        // user's dead-key state is unchanged for the next key.
        let mut flush = [0_u16; 8];
        // SAFETY: same buffers and a harmless key.
        let _ = unsafe { ToUnicodeEx(VK_SPACE.0.into(), scan, bytes, &mut flush, 0, Some(layout)) };
        let mut restore = [0_u16; 8];
        // SAFETY: re-arm the dead key for the following keystroke.
        let _ = unsafe { ToUnicodeEx(vk, scan, bytes, &mut restore, 0, Some(layout)) };
        return None;
    }
    if count == 0 {
        return None;
    }
    String::from_utf16_lossy(&buffer[..count as usize])
        .chars()
        .next()
}

fn inject(commands: &[Command]) {
    let inputs: Vec<INPUT> = commands.iter().map(|command| input_for(*command)).collect();
    if inputs.is_empty() {
        return;
    }
    // SAFETY: the slice owns every input and the size is the struct's.
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

fn input_for(command: Command) -> INPUT {
    match command {
        Command::BackspaceDown => virtual_input(VK_BACK.0, 0),
        Command::BackspaceUp => virtual_input(VK_BACK.0, KEYEVENTF_KEYUP.0),
        Command::UnicodeDown(unit) => unicode_input(unit, 0),
        Command::UnicodeUp(unit) => unicode_input(unit, KEYEVENTF_UNICODE.0 | KEYEVENTF_KEYUP.0),
    }
}

fn virtual_input(vk: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: KEYBD_EVENT_FLAGS(flags),
                time: 0,
                dwExtraInfo: INJECTED_TAG,
            },
        },
    }
}

fn unicode_input(unit: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: KEYBD_EVENT_FLAGS(KEYEVENTF_UNICODE.0 | flags),
                time: 0,
                dwExtraInfo: INJECTED_TAG,
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    static HOST_LOCK: StdMutex<()> = StdMutex::new(());

    #[derive(Default)]
    struct Recorded {
        shows: Vec<CandidateCard>,
        selected: Vec<usize>,
        hides: usize,
    }

    struct FakeHost(Arc<StdMutex<Recorded>>);

    impl CandidateHost for FakeHost {
        fn show(&self, card: CandidateCard) {
            self.0.lock().unwrap().shows.push(card);
        }

        fn set_selected(&self, index: usize) {
            self.0.lock().unwrap().selected.push(index);
        }

        fn hide(&self) {
            self.0.lock().unwrap().hides += 1;
        }
    }

    fn type_char(runtime: &mut Runtime, ch: char) {
        let key = HookKey {
            vk: ch.to_ascii_uppercase() as u32,
            scan: 0,
            flags: 0,
            extra_info: 0,
        };
        let event = key::event(key, Some(ch), Modifiers::default());
        let edit = runtime.session.key(event);
        if runtime.session.is_composing() {
            candidates::apply_display_edit(&mut runtime.displayed, &edit);
        } else {
            runtime.displayed.clear();
        }
    }

    fn fixed_session() -> Session {
        let document = avro_config::shipped_layout_document("jatiya-modern")
            .expect("the studio Jatiya layout is shipped");
        let layout = avro_core::layout::load_json(document.as_bytes())
            .expect("the studio Jatiya layout parses");
        let mut session = Session::new(layout).expect("the fixed layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        session
    }

    fn bijoy_fixed_session() -> Session {
        let document = include_str!("../../../tests/fixtures/studio/bijoy-layout.json");
        let layout = avro_core::layout::load_json(document.as_bytes())
            .expect("the studio Bijoy layout parses");
        let mut session = Session::new(layout).expect("the fixed layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        session
    }

    fn ctrl_state() -> KeyboardState {
        KeyboardState {
            ctrl: true,
            ..KeyboardState::default()
        }
    }

    /// A runtime whose session is a fixed layout in the requested output mode,
    /// with a recording candidate host installed.
    fn typed_fixed_runtime(session: Session) -> (Runtime, Arc<StdMutex<Recorded>>) {
        let store = Arc::new(HookStore::default());
        store.reload_with(None);
        let mut runtime = Runtime::new(store);
        runtime.session = session;
        let recorded = Arc::new(StdMutex::new(Recorded::default()));
        // SAFETY of the test harness: every test taking HOST_LOCK owns the slot.
        set_candidate_host(Arc::new(FakeHost(Arc::clone(&recorded))));
        (runtime, recorded)
    }

    /// Types one physical key straight into the runtime's engine and refreshes
    /// the candidate card, without going through `SendInput` (a unit test must
    /// never type into the focused desktop window).
    fn type_fixed(runtime: &mut Runtime, vk: u32, shift: bool) {
        let key = HookKey {
            vk,
            scan: 0,
            flags: 0,
            extra_info: 0,
        };
        let state = KeyboardState {
            shift,
            ..KeyboardState::default()
        };
        let event = key::event(key, None, state.into());
        let _ = runtime.session.key(event);
        runtime.displayed = runtime
            .session
            .fixed_word()
            .filter(|word| !word.is_empty())
            .map(|word| rendered_word(&runtime.session, &word))
            .unwrap_or_default();
        let config = runtime.store.config();
        runtime.refresh_candidates(&config);
    }

    #[test]
    fn fixed_layout_typing_shows_candidates_and_unassigned_key_keeps_them() {
        let _host = HOST_LOCK.lock().unwrap();
        let store = Arc::new(HookStore::default());
        store.reload_with(None);
        let mut runtime = Runtime::new(store);
        runtime.session = bijoy_fixed_session();
        let recorded = Arc::new(StdMutex::new(Recorded::default()));
        set_candidate_host(Arc::new(FakeHost(Arc::clone(&recorded))));
        let config = runtime.store.config();

        for (vk, shift) in [
            (b'H' as u32, false),
            (b'F' as u32, false),
            (b'Q' as u32, true),
            (b'V' as u32, true),
        ] {
            let key = HookKey {
                vk,
                scan: 0,
                flags: 0,
                extra_info: 0,
            };
            let modifiers = Modifiers {
                shift,
                ..Modifiers::default()
            };
            let event = key::event(key, None, modifiers);
            let _ = runtime.session.key(event);
            runtime.displayed = runtime
                .session
                .fixed_word()
                .filter(|word| !word.is_empty())
                .map(|word| rendered_word(&runtime.session, &word))
                .unwrap_or_default();
            runtime.refresh_candidates(&config);
        }

        assert_eq!(runtime.session.fixed_word().as_deref(), Some("বাংল"));
        let shows = recorded.lock().unwrap().shows.clone();
        assert_eq!(shows.len(), 4, "one candidate card per typed key");
        let last = shows.last().expect("last card");
        assert!(last.items.len() > 1, "বাংল has several candidates");
        assert!(runtime.suggestion.is_some());
        let hides_before = recorded.lock().unwrap().hides;
        let unassigned = HookKey {
            vk: 0xE8,
            scan: 0,
            flags: 0,
            extra_info: 0,
        };
        assert_eq!(runtime.handle(unassigned), HookOutcome::Pass);
        assert_eq!(runtime.session.fixed_word().as_deref(), Some("বাংল"));
        assert!(runtime.suggestion.is_some());
        assert_eq!(recorded.lock().unwrap().hides, hides_before);
    }

    #[test]
    fn test_fixed_layout_reph_and_prekar_conjunct_through_hook_runtime() {
        let _host = HOST_LOCK.lock().unwrap();

        // ব + া + ি + ষ + Reph + ক, through the hook runtime's shared session.
        let (mut runtime, _recorded) = typed_fixed_runtime(fixed_session());
        for (vk, shift) in [
            (b'H' as u32, false),
            (b'F' as u32, false),
            (b'D' as u32, false),
            (b'N' as u32, true),
            (b'A' as u32, true),
            (b'J' as u32, false),
        ] {
            type_fixed(&mut runtime, vk, shift);
        }
        assert_eq!(
            runtime.session.fixed_word().as_deref(),
            Some("বার্ষিক"),
            "the hook runtime sees the reph before the kar-bearing syllable"
        );

        // ি + ষ + ্ + ক through the hook runtime.
        let (mut runtime, _recorded) = typed_fixed_runtime(fixed_session());
        for (vk, shift) in [
            (b'D' as u32, false),
            (b'N' as u32, true),
            (b'G' as u32, false),
            (b'J' as u32, false),
        ] {
            type_fixed(&mut runtime, vk, shift);
        }
        assert_eq!(
            runtime.session.fixed_word().as_deref(),
            Some("ষ্কি"),
            "the hook runtime keeps the conjunct and places the kar after it"
        );
    }

    #[test]
    fn test_fixed_layout_arrow_keys_pass_through_the_hook() {
        for vk in [0x25, 0x27, 0x26, 0x28, 0x09, 0x1B, 0x2E, 0x24, 0x23] {
            assert!(is_fixed_passthrough_key(vk), "{vk:#x}");
        }
        for vk in [b'A' as u32, 0x20, 0x0D, 0x08] {
            assert!(!is_fixed_passthrough_key(vk), "{vk:#x}");
        }
        for vk in [0x25, 0x27, 0x26, 0x28, 0x09] {
            let mut session = fixed_session();
            let typed = session.key(avro_core::KeyEvent::key(
                b'J' as u32,
                avro_core::Phase::Down,
            ));
            assert_eq!(typed.insert, "\u{0995}");
            let edit = session.key(avro_core::KeyEvent::key(vk, avro_core::Phase::Down));
            let hook_plan = plan(&edit);
            assert!(
                hook_plan.pass_to_host,
                "fixed key {vk:#x} must reach the host"
            );
            assert!(hook_plan.commands().is_empty());
            assert!(session.fixed_word().is_none_or(|word| word.is_empty()));
        }
    }

    #[test]
    fn test_fixed_layout_space_and_backspace_have_edits() {
        let mut session = fixed_session();
        let _ = session.key(avro_core::KeyEvent::key(
            b'J' as u32,
            avro_core::Phase::Down,
        ));
        let space = session.key(avro_core::KeyEvent::key(0x20, avro_core::Phase::Down));
        let space_plan = plan(&space);
        assert!(space_plan.pass_to_host, "Space reaches the host");
        assert!(!space_plan.replaces_text(), "the host inserts the space");

        let _ = session.key(avro_core::KeyEvent::key(
            b'J' as u32,
            avro_core::Phase::Down,
        ));
        let backspace = session.key(avro_core::KeyEvent::key(0x08, avro_core::Phase::Down));
        let backspace_plan = plan(&backspace);
        assert_eq!(backspace_plan.backspaces, 1);
        assert!(backspace_plan.units.is_empty());
        assert!(!backspace_plan.pass_to_host);
    }

    #[test]
    fn typing_a_phonetic_word_refreshes_and_commits_the_first_row() {
        let _host = HOST_LOCK.lock().unwrap();
        let store = Arc::new(HookStore::default());
        store.reload_with(None);
        let mut runtime = Runtime::new(store);
        runtime.session.set_keyboard_mode(KeyboardMode::Bangla);
        let recorded = Arc::new(StdMutex::new(Recorded::default()));
        set_candidate_host(Arc::new(FakeHost(Arc::clone(&recorded))));

        let config = runtime.store.config();
        for ch in "ama".chars() {
            type_char(&mut runtime, ch);
            runtime.refresh_candidates(&config);
        }

        let shows = recorded.lock().unwrap().shows.clone();
        assert_eq!(shows.len(), 3, "one candidate card per typed letter");
        let last = shows.last().expect("last card");
        assert!(last.items.len() > 1, "ama has several candidates");
        assert_eq!(last.active, 0);
        let selected = runtime
            .suggestion
            .as_ref()
            .and_then(|list| list.selected_text())
            .map(str::to_owned)
            .expect("selected row");
        // Only commit with no injection: the first row is the displayed word.
        assert_eq!(
            rendered_word(&runtime.session, &selected),
            runtime.displayed
        );
        assert_eq!(runtime.displayed, "আমা");
        let hides_before = recorded.lock().unwrap().hides;
        assert!(runtime.commit_candidate(None, ""));
        assert!(runtime.suggestion.is_none());
        assert!(!runtime.session.is_composing());
        assert_eq!(recorded.lock().unwrap().hides, hides_before + 1);
    }

    #[test]
    fn test_ctrl_backspace_is_passthrough_in_fixed_layouts() {
        let _host = HOST_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        for mode in [OutputMode::Unicode, OutputMode::Ansi] {
            let mut session = bijoy_fixed_session();
            session.set_mode(mode);
            let (mut runtime, recorded) = typed_fixed_runtime(session);
            // Type `বাংলা` first so a fixed word and candidate card exist.
            for (vk, shift) in [
                (b'H' as u32, false),
                (b'F' as u32, false),
                (b'Q' as u32, true),
                (b'V' as u32, true),
            ] {
                type_fixed(&mut runtime, vk, shift);
            }
            assert!(runtime.suggestion.is_some(), "{mode:?} card is up");
            let shows_before = recorded.lock().unwrap().shows.len();
            assert!(shows_before >= 4);

            let key = HookKey {
                vk: VK_BACK.0 as u32,
                scan: 0,
                flags: 0,
                extra_info: 0,
            };
            assert_eq!(
                runtime.handle_with_keyboard(key, &[0u8; 256], ctrl_state()),
                HookOutcome::Pass,
                "{mode:?}: Ctrl+Backspace must pass through to the host"
            );
            // The fixed word and the card were forgotten; nothing was injected.
            assert!(
                runtime
                    .session
                    .fixed_word()
                    .is_none_or(|word| word.is_empty()),
                "{mode:?}: Ctrl+Backspace ends the fixed word"
            );
            assert!(runtime.suggestion.is_none());
            assert!(runtime.displayed.is_empty());
            assert_eq!(
                runtime.swallow_up, None,
                "{mode:?}: the key-up must not be swallowed either"
            );
        }
    }

    #[test]
    fn test_ctrl_a_c_v_passthrough() {
        assert!(arbitration::is_plain_ctrl_chord(Modifiers {
            ctrl: true,
            ..Modifiers::default()
        }));
        // AltGr is Ctrl+Alt, not a plain Ctrl shortcut.
        assert!(!arbitration::is_plain_ctrl_chord(Modifiers {
            ctrl: true,
            alt: true,
            ..Modifiers::default()
        }));
        // Win+Ctrl is a shell chord, not a plain Ctrl one.
        assert!(!arbitration::is_plain_ctrl_chord(Modifiers {
            ctrl: true,
            win: true,
            ..Modifiers::default()
        }));

        let _host = HOST_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        for vk in [
            b'A' as u32,
            b'C' as u32,
            b'V' as u32,
            b'X' as u32,
            b'Z' as u32,
        ] {
            let mut session = bijoy_fixed_session();
            session.set_mode(OutputMode::Unicode);
            let (mut runtime, _recorded) = typed_fixed_runtime(session);
            // Start a fixed word so a broken implementation would try to
            // translate or swallow the chord.
            type_fixed(&mut runtime, b'H' as u32, false);
            let key = HookKey {
                vk,
                scan: 0,
                flags: 0,
                extra_info: 0,
            };
            assert_eq!(
                runtime.handle_with_keyboard(key, &[0u8; 256], ctrl_state()),
                HookOutcome::Pass,
                "Ctrl+{vk:#x} must be passed through natively"
            );
            assert!(runtime.suggestion.is_none());
            assert!(runtime.displayed.is_empty());
            assert_eq!(runtime.swallow_up, None);
        }
    }

    #[test]
    fn test_fixed_layout_suggestions_in_both_unicode_and_ansi() {
        let _host = HOST_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        for mode in [OutputMode::Unicode, OutputMode::Ansi] {
            let mut session = bijoy_fixed_session();
            session.set_mode(mode);
            let (mut runtime, recorded) = typed_fixed_runtime(session);
            // Type `আম`: in the Bijoy studio keymap `Shift+KeyF` is `অ`, a
            // following bare `KeyF` composes it into `আ`, and `KeyM` is `ম`.
            // The candidate card must open in both output modes.
            type_fixed(&mut runtime, b'F' as u32, true);
            type_fixed(&mut runtime, b'F' as u32, false);
            type_fixed(&mut runtime, b'M' as u32, false);
            let shows = recorded.lock().unwrap().shows.clone();
            assert!(
                shows.len() >= 2,
                "{mode:?}: one card per typed key, got {}",
                shows.len()
            );
            let last = shows.last().expect("last card");
            assert!(
                last.items.len() > 1,
                "{mode:?}: `আম` must offer several suggestions, got {:?}",
                last.items
            );
            assert!(
                last.items.iter().any(|word| word == "আমার"),
                "{mode:?}: `আমার` must be among the suggestions, got {:?}",
                last.items
            );
            assert!(runtime.suggestion.is_some(), "{mode:?}: card is showing");
        }
    }

    #[test]
    fn test_no_stray_backspaces_during_normal_typing() {
        let _host = HOST_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        for mode in [OutputMode::Unicode, OutputMode::Ansi] {
            let mut session = bijoy_fixed_session();
            session.set_mode(mode);
            let (mut runtime, _recorded) = typed_fixed_runtime(session);
            // `বাংলা` in Bijoy: `KeyH`, `KeyF`, `Shift+KeyQ`, `Shift+KeyV`,
            // `KeyF`. In Unicode none of these should erase anything; the
            // document is built by appending only.
            let mut document = String::new();
            for (vk, shift) in [
                (b'H' as u32, false),
                (b'F' as u32, false),
                (b'Q' as u32, true),
                (b'V' as u32, true),
                (b'F' as u32, false),
            ] {
                // Drive the engine directly so the test can assert on the
                // edit: the hook's own effects are not visible here.
                let key = HookKey {
                    vk,
                    scan: 0,
                    flags: 0,
                    extra_info: 0,
                };
                let modifiers = Modifiers {
                    shift,
                    ..Modifiers::default()
                };
                let event = key::event(key, None, modifiers);
                let edit = runtime.session.key(event);
                if mode == OutputMode::Unicode {
                    assert_eq!(
                        edit.erase, 0,
                        "Unicode fixed typing must not erase on {vk:#x}"
                    );
                }
                let units: Vec<u16> = document.encode_utf16().collect();
                let keep = units.len().saturating_sub(edit.erase as usize);
                let mut text = String::from_utf16(&units[..keep]).expect("valid prefix");
                text.push_str(&edit.insert);
                document = text;
            }
            if mode == OutputMode::Unicode {
                assert_eq!(document, "বাংলা");
            }
        }
    }

    #[test]
    fn a_zero_or_offscreen_caret_is_rejected() {
        let zero = ScreenRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        assert!(!valid_caret(&zero), "the default rectangle");
        let point = ScreenRect {
            left: 40,
            top: 40,
            right: 40,
            bottom: 40,
        };
        assert!(!valid_caret(&point), "a zero-area point is not a caret");
        let flat = ScreenRect {
            left: 40,
            top: 40,
            right: 41,
            bottom: 40,
        };
        assert!(valid_caret(&flat), "a zero-height caret on screen");
        let outside = ScreenRect {
            left: -100_000,
            top: -100_000,
            right: -99_990,
            bottom: -99_980,
        };
        assert!(!valid_caret(&outside), "off every monitor");
        let outside_flat = ScreenRect {
            left: -100_000,
            top: -100_000,
            right: -100_000,
            bottom: -100_000,
        };
        assert!(
            !valid_caret(&outside_flat),
            "a zero-height caret off every monitor"
        );
        let caret = ScreenRect {
            left: 120,
            top: 80,
            right: 121,
            bottom: 100,
        };
        assert!(valid_caret(&caret), "a real caret on screen");
    }

    #[test]
    fn a_caret_outside_the_foreground_window_is_rejected() {
        let foreground = ScreenRect {
            left: 100,
            top: 100,
            right: 800,
            bottom: 600,
        };
        let inside = ScreenRect {
            left: 240,
            top: 220,
            right: 241,
            bottom: 244,
        };
        assert!(valid_caret_in(&inside, Some(&foreground)));
        let stray = ScreenRect {
            left: 40,
            top: 40,
            right: 41,
            bottom: 60,
        };
        assert!(valid_caret(&stray), "the stray caret is on screen");
        assert!(!valid_caret_in(&stray, Some(&foreground)));
        assert!(!anchor_in_bounds(&stray, &foreground));
    }

    #[test]
    fn the_foreground_fallback_anchor_is_inset_and_scaled_by_dpi() {
        let bounds = ScreenRect {
            left: 200,
            top: 100,
            right: 1200,
            bottom: 800,
        };
        let at_96 = foreground_anchor_from(&bounds, 1.0);
        assert_eq!((at_96.left, at_96.top), (212, 140));
        assert_eq!((at_96.right, at_96.bottom), (212, 140));
        let at_144 = foreground_anchor_from(&bounds, 1.5);
        assert_eq!((at_144.left, at_144.top), (218, 160));
        assert_eq!((at_144.right, at_144.bottom), (218, 160));
    }
}
