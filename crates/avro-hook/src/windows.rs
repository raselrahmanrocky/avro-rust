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
//! yields only when a valid Avro TSF context is active in the foreground --
//! the class is registered, the config enables the Avro profile, the focused
//! process has the TSF DLL loaded, and the focused thread is on the Bengali
//! (`bn-BD`) layout that hosts the profile. Everything else (elevated apps,
//! consoles, the native US keyboard) falls back to the hook. The configured
//! engine preference applies to ANSI output as well; the hook no longer forces
//! ANSI to HookOnly. Configured global hotkeys, modified shortcuts and
//! host-only keys (function, media, browser, launch, IME and system keys) are
//! always passed through untouched.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use avro_config::AvroConfig;
use avro_core::dispatch::{KeyboardMode, PHONETIC_LAYOUT_ID};
use avro_core::layout::{Layout, LayoutId};
use avro_core::suggestion::MAX_CANDIDATES;
use avro_core::{Modifiers, Session, Suggestion, SuggestionOptions};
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
use crate::plan::{Command, HookPlan, plan, plan_fixed};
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
    /// The configuration version the cached [`last_env`](Runtime::last_env) was
    /// observed with, so a settings change re-observes the foreground.
    last_env_version: u64,
    /// The keyboard layout handle observed with the cached environment. The
    /// layout can change while the foreground window stays the same
    /// (`Win+Space`), so it is part of the cache key.
    last_layout: isize,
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
            last_env_version: 0,
            last_layout: 0,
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

    /// The arbitration environment for the focused window under the loaded
    /// config.
    ///
    /// The registry probe and the process module snapshot are cached per
    /// foreground window and config version. The keyboard layout is cheap to
    /// read and can change without the foreground window changing, so it is
    /// part of the cache key too. A focus or layout change ends the word in
    /// progress before the new owner takes over; a config change was already
    /// handled by `reload_if_needed`.
    fn environment(&mut self, config: &AvroConfig) -> Environment {
        // SAFETY: no arguments; returns the foreground window or null.
        let hwnd = unsafe { GetForegroundWindow() };
        let raw = hwnd.0 as isize;
        let layout = window_layout(hwnd).unwrap_or(0);
        let version = config.config_version;
        if raw == self.last_hwnd
            && raw != 0
            && version == self.last_env_version
            && layout == self.last_layout
        {
            return self.last_env;
        }
        if self.last_hwnd != 0 && (raw != self.last_hwnd || layout != self.last_layout) {
            self.finish_composition_and_hide();
        }
        let env = observe_environment(hwnd, config);
        self.last_hwnd = raw;
        self.last_env_version = version;
        self.last_layout = layout;
        self.last_env = env;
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
                backspaces: candidates::grapheme_clusters(&self.displayed),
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
        if let Some(hook_plan) =
            candidate_commit_plan(&self.session, &self.displayed, &text, suffix)
        {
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
        // Phonetic candidates belong to an open composition and follow the
        // phonetic suggestion setting. Fixed-layout word prediction follows its
        // own `fixed_layouts.enable_word_prediction` switch and can open without
        // a composition, because a fixed layout writes straight to the document
        // and never composes.
        let show = if self.session.is_phonetic() {
            config.phonetic.show_suggestion_window && self.session.is_composing()
        } else {
            config.fixed_layouts.enable_word_prediction
        };
        if !show {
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

        // The configured engine preference applies to ANSI output too: TSF now
        // emits ANSI itself, so Auto yields for ANSI when a valid Avro TSF
        // context is active and TsfOnly never handles in the hook. Only
        // HookOnly, or the Auto fallback outside a TSF context, translates here.
        let mode = config.general.input_backend_mode;
        let env = self.environment(&config);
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

        // Keys that never type text in Avro -- function keys, browser, media
        // and launch keys, IME/system keys and the reserved ranges -- belong to
        // the focused application. End the word in progress first (the
        // phonetic composition is committed, the fixed word buffer is dropped
        // and the candidate card hidden), then pass the key to the next hook
        // untouched. Checked after candidate navigation and Escape so those
        // keep their meaning, and before the engine so a shortcut key can never
        // be translated, swallowed or leave stale state behind.
        if is_host_only_key(hook_key.vk) {
            self.finish_composition_and_hide();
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
        let phonetic = self.session.is_phonetic();
        let before = self.displayed.clone();
        let edit = self.session.key(event);
        let mut desync = false;
        let hook_plan = if phonetic {
            plan(&edit)
        } else {
            // A fixed layout types straight into the document. It has no host
            // composition, so `displayed` is the hook's transient word buffer:
            // the exact text it injected since the last word boundary. Clamp
            // the engine's erase to that buffer so a pre-base kar or reph
            // rewrite can never backspace into already-committed text.
            let (plan, out_of_sync) = plan_fixed(&before, &edit);
            desync = out_of_sync;
            plan
        };
        if phonetic {
            if self.session.is_composing() {
                candidates::apply_display_edit(&mut self.displayed, &edit);
            } else {
                self.displayed.clear();
            }
        } else if edit.is_noop() && !edit.swallow {
            // A fixed-layout key the engine does not translate (punctuation,
            // Space, Enter, an unbound key) belongs to the host. End the
            // transient word here so its buffer and the document stay in step
            // and the next key starts from an empty boundary.
            self.session.reset();
            self.displayed.clear();
            self.clear_candidates();
        } else if desync {
            // The engine asked to erase more than the transient word holds.
            // Send only the clamped correction and drop the word state so a
            // later key can never reach back into committed text.
            self.displayed.clear();
            self.session.reset();
            self.clear_candidates();
        } else {
            // The document now shows the engine's intended word. Track that
            // exact word (in code units) instead of replaying a code-unit edit
            // with cluster-sized backspaces.
            let available = u32::try_from(before.encode_utf16().count()).unwrap_or(u32::MAX);
            let clamped_erase = edit.erase.min(available);
            let mut target = before.clone();
            candidates::apply_display_edit(
                &mut target,
                &avro_core::Edit {
                    erase: clamped_erase,
                    insert: edit.insert.clone(),
                    ..edit.clone()
                },
            );
            self.displayed = target;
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

/// The replacement that commits candidate `text` over the word the document
/// currently shows.
///
/// `displayed` is the rendered word on screen (the exact UTF-16 units the hook
/// typed or previewed, already in the session's output encoding), so the plan
/// erases all of it and inserts the candidate rendered in the session's output
/// mode plus the delimiter `suffix`. This is what makes a click or number key
/// replace the full prefix in both Unicode and ANSI modes. `None` when the
/// document already shows the committed word.
fn candidate_commit_plan(
    session: &Session,
    displayed: &str,
    text: &str,
    suffix: &str,
) -> Option<HookPlan> {
    let mut insert = rendered_word(session, text);
    insert.push_str(suffix);
    if insert == displayed {
        return None;
    }
    Some(HookPlan {
        backspaces: candidates::grapheme_clusters(displayed),
        units: insert.encode_utf16().collect(),
        pass_to_host: false,
    })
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

/// Whether a virtual key is a host-only key the typing engine must never see.
///
/// These keys produce no text in Avro: function keys, browser/media/launch
/// keys, IME and system-control keys, toggles, mouse buttons and the reserved
/// gaps in the virtual-key table. They belong to the focused application
/// (shortcuts, menus, media control), so the hook ends any word in progress and
/// lets the key continue down the hook chain untouched.
///
/// Text, editing, navigation and candidate-navigation keys are deliberately not
/// in the set, and neither are the modifier keys (Shift, Ctrl, Alt, Windows,
/// Caps Lock), which [`handle`](Runtime::handle) passes through before any
/// word processing so chords keep working.
fn is_host_only_key(vk: u32) -> bool {
    matches!(
        vk,
        // Mouse buttons, Break and Clear: never text.
        0x01..=0x07 | 0x0C
            // Undefined gaps in the virtual-key table.
            | 0x0A | 0x0B | 0x0E | 0x0F
            // Pause and the IME/mode keys (Hangul, Hanja, Kana, Junja, Final,
            // Convert, NonConvert, Accept, ModeChange).
            | 0x13 | 0x15..=0x1A | 0x1C..=0x1F
            // Select, Print, Execute, PrintScreen and Help.
            | 0x29..=0x2C | 0x2F
            // Undefined gap after the digits.
            | 0x3A..=0x40
            // Applications (context menu) and Sleep.
            | 0x5D | 0x5E
            // F1 through F24.
            | 0x70..=0x87
            // Undefined gap after the function keys.
            | 0x88..=0x8F
            // Num Lock, Scroll Lock, the OEM Fujitsu keys and the gap after them.
            | 0x90..=0x9F
            // Browser, volume, media and application-launch keys.
            | 0xA6..=0xB9
            // Reserved/gamepad range, the unused key before VK_OEM_AX and the
            // reserved E0 key.
            | 0xC3..=0xDA | 0xE0
            // ICO help/00, VK_PROCESSKEY, ICO_CLEAR and the Packet key.
            | 0xE3..=0xE7
            // OEM/reserved keys and the ATTN..OEM_CLEAR range.
            | 0xE9..=0xFF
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

/// The keyboard layout handle of the thread that owns `hwnd`.
///
/// `None` when the window is null or has no thread, so a failed lookup can
/// never fall back to the hook process's own layout (`GetKeyboardLayout(0)`).
fn window_layout(hwnd: HWND) -> Option<isize> {
    if hwnd.0.is_null() {
        return None;
    }
    // SAFETY: the process-id out pointer is optional; the return value is the
    // owning thread id, or zero on failure.
    let thread_id = unsafe { GetWindowThreadProcessId(hwnd, None) };
    if thread_id == 0 {
        return None;
    }
    // SAFETY: `thread_id` was returned by Windows for a live window, and a null
    // result is handled by the caller as "no Bangla layout".
    let layout = unsafe { GetKeyboardLayout(thread_id) };
    Some(layout.0 as isize)
}

/// Whether the thread owning `hwnd` is on the Bengali (`bn-BD`) layout that
/// hosts the Avro TSF profile.
fn tsf_layout_active(hwnd: HWND) -> bool {
    window_layout(hwnd).is_some_and(arbitration::layout_is_bangla)
}

/// Observes the foreground window and builds its arbitration environment.
///
/// The registry and process probes are the expensive part; [`Runtime::environment`]
/// caches the result per foreground window, keyboard layout and config version.
fn observe_environment(hwnd: HWND, config: &AvroConfig) -> Environment {
    arbitration::environment_from(
        config,
        arbitration::Foreground {
            tsf_registered: tsf_registered(),
            tsf_loaded: tsf_loaded_in_process(hwnd),
            bangla_layout: tsf_layout_active(hwnd),
        },
    )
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
    use avro_core::OutputMode;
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

    /// A hook store loaded from a temporary settings file holding `config`.
    ///
    /// Returns the store and the folder so the caller can clean it up.
    fn store_with_config(
        name: &str,
        config: serde_json::Value,
    ) -> (Arc<HookStore>, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("avro-hook-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp folder");
        let root = serde_json::json!({ "config": config });
        std::fs::write(
            dir.join(crate::store::SETTINGS_FILE),
            serde_json::to_string(&root).expect("settings serialize"),
        )
        .expect("settings file");
        let store = Arc::new(HookStore::default());
        store.reload_with(Some(dir.clone()));
        (store, dir)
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
    fn fixed_prekar_and_reph_edits_stay_inside_the_uncommitted_word() {
        // Simulate the document the hook builds: "ক " is already committed,
        // the fixed word is the hook's transient buffer. Every backspace must
        // stay inside that buffer and never reach the committed prefix.
        let committed = "ক ";
        let mut session = fixed_session();
        let mut displayed = String::new();
        let tokens: [(u32, bool); 6] = [
            (b'H' as u32, false),
            (b'F' as u32, false),
            (b'D' as u32, false),
            (b'N' as u32, true),
            (b'A' as u32, true),
            (b'J' as u32, false),
        ];
        for (vk, shift) in tokens {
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
            let edit = session.key(key::event(key, None, modifiers));
            let before = displayed.clone();
            let (hook_plan, desync) = plan_fixed(&before, &edit);
            assert!(!desync, "the buffer is in step with the engine");
            assert!(
                hook_plan.backspaces <= candidates::grapheme_clusters(&before),
                "vk {vk:#x}: backspaces {} exceed the uncommitted word {before:?}",
                hook_plan.backspaces
            );
            // The hook tracks the engine's intended word in code units.
            let available = u32::try_from(before.encode_utf16().count()).unwrap_or(u32::MAX);
            let clamped_erase = edit.erase.min(available);
            let mut target = before.clone();
            candidates::apply_display_edit(
                &mut target,
                &avro_core::Edit {
                    erase: clamped_erase,
                    insert: edit.insert.clone(),
                    ..edit.clone()
                },
            );
            displayed = target;
            assert!(
                format!("{committed}{displayed}").starts_with(committed),
                "vk {vk:#x}: committed prefix stays intact"
            );
        }
        assert_eq!(displayed, "বার্ষিক");
        assert_eq!(format!("{committed}{displayed}"), "ক বার্ষিক");
    }

    #[test]
    fn a_host_owned_fixed_key_ends_the_transient_word() {
        // A key the fixed engine does not translate (here the OEM 102 key,
        // which this layout does not map) is a word boundary: it returns a
        // passing no-op, so the hook resets its transient buffer instead of
        // letting the next edit diff across the boundary.
        let mut session = fixed_session();
        let _ = session.key(avro_core::KeyEvent::key(
            b'J' as u32,
            avro_core::Phase::Down,
        ));
        assert_eq!(session.fixed_word().as_deref(), Some("ক"));
        let unbound = session.key(avro_core::KeyEvent::key(0xE2, avro_core::Phase::Down));
        assert!(
            unbound.is_noop() && !unbound.swallow,
            "an unbound key belongs to the host"
        );
        // The hook's boundary branch resets the session; a following key then
        // starts a fresh word with no erase.
        session.reset();
        let next = session.key(avro_core::KeyEvent::key(
            b'J' as u32,
            avro_core::Phase::Down,
        ));
        assert_eq!(next.erase, 0);
        assert_eq!(next.insert, "ক");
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
    fn fixed_layout_candidates_follow_enable_word_prediction() {
        let _host = HOST_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());

        // Prediction on (the default): the card opens while a fixed word is
        // being typed, even though a fixed layout is never "composing".
        let (mut runtime, recorded) = typed_fixed_runtime(bijoy_fixed_session());
        assert!(
            runtime.store.config().fixed_layouts.enable_word_prediction,
            "prediction defaults on"
        );
        for (vk, shift) in [
            (b'F' as u32, true),
            (b'F' as u32, false),
            (b'M' as u32, false),
        ] {
            type_fixed(&mut runtime, vk, shift);
        }
        assert_eq!(runtime.session.fixed_word().as_deref(), Some("আম"));
        assert!(
            runtime.suggestion.is_some(),
            "prediction on: the card is up"
        );
        assert!(
            !recorded.lock().unwrap().shows.is_empty(),
            "prediction on: the host was asked to show a card"
        );

        // Prediction off: typing still builds the fixed word, but no candidate
        // card is requested or kept.
        let (store, dir) = store_with_config(
            "fixed-prediction-off",
            serde_json::json!({ "fixed_layouts": { "enable_word_prediction": false } }),
        );
        assert!(!store.config().fixed_layouts.enable_word_prediction);
        let mut runtime = Runtime::new(store);
        runtime.session = bijoy_fixed_session();
        let recorded = Arc::new(StdMutex::new(Recorded::default()));
        set_candidate_host(Arc::new(FakeHost(Arc::clone(&recorded))));
        for (vk, shift) in [
            (b'F' as u32, true),
            (b'F' as u32, false),
            (b'M' as u32, false),
        ] {
            type_fixed(&mut runtime, vk, shift);
        }
        assert_eq!(
            runtime.session.fixed_word().as_deref(),
            Some("আম"),
            "prediction off: the fixed word is still typed"
        );
        assert!(
            runtime.suggestion.is_none(),
            "prediction off: no suggestion is kept"
        );
        assert!(
            recorded.lock().unwrap().shows.is_empty(),
            "prediction off: the host is never asked to show a card"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phonetic_candidates_follow_show_suggestion_window() {
        let _host = HOST_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let (store, dir) = store_with_config(
            "phonetic-suggestion-off",
            serde_json::json!({ "phonetic": { "show_suggestion_window": false } }),
        );
        assert!(!store.config().phonetic.show_suggestion_window);
        let mut runtime = Runtime::new(store);
        runtime.session.set_keyboard_mode(KeyboardMode::Bangla);
        let recorded = Arc::new(StdMutex::new(Recorded::default()));
        set_candidate_host(Arc::new(FakeHost(Arc::clone(&recorded))));
        let config = runtime.store.config();
        for ch in "ama".chars() {
            type_char(&mut runtime, ch);
            runtime.refresh_candidates(&config);
        }
        // The composition still runs; only the popup is suppressed.
        assert!(
            runtime.session.is_composing(),
            "phonetic composition is open"
        );
        assert!(runtime.suggestion.is_none(), "no suggestion is kept");
        assert!(
            recorded.lock().unwrap().shows.is_empty(),
            "the host is never asked to show a card"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn host_only_keys_are_classified() {
        // Function keys F1 through F24.
        for vk in 0x70..=0x87 {
            assert!(is_host_only_key(vk), "F-key {vk:#x}");
        }
        // Browser, volume, media and launch keys.
        for vk in [
            0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xAB, 0xAC, 0xAD, 0xAE, 0xAF, 0xB0, 0xB1, 0xB2, 0xB3,
            0xB4, 0xB5, 0xB6, 0xB7,
        ] {
            assert!(is_host_only_key(vk), "media/browser key {vk:#x}");
        }
        // IME/process/packet keys and system keys.
        for vk in [
            0x03, 0x0C, 0x13, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1C, 0x1D, 0x1E, 0x1F, 0x29,
            0x2A, 0x2B, 0x2C, 0x2F, 0x5D, 0x5E, 0x90, 0x91, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7,
        ] {
            assert!(is_host_only_key(vk), "system key {vk:#x}");
        }
        // Text, editing, navigation, modifier and candidate-navigation keys the
        // engine or the runtime handles stay out of the set.
        for vk in [
            0x08, 0x09, 0x0D, 0x1B, 0x20, // Backspace, Tab, Enter, Escape, Space
            0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, // navigation and arrows
            0x2D, 0x2E, // Insert, Delete
            0x30, 0x39, // digits
            0x41, 0x5A, // letters
            0x60, 0x69, 0x6A, 0x6B, 0x6D, 0x6E, 0x6F, // numpad and operators
            0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, // OEM punctuation
            0xDB, 0xDC, 0xDD, 0xDE, 0xDF, 0xE2, // OEM punctuation and backslash
            0x10, 0x11, 0x12, 0x14, 0x5B, 0x5C, 0xA0, 0xA5, // modifiers
        ] {
            assert!(!is_host_only_key(vk), "engine key {vk:#x}");
        }
        // The placeholder key is handled before the key reaches this check and
        // must not be classified as host-only here.
        assert!(!is_host_only_key(0xE8));
    }

    #[test]
    fn host_only_keys_end_the_word_and_pass_through() {
        let _host = HOST_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());

        // Fixed layout: an F-key drops the word buffer and card, passes through
        // and never swallows its key-up.
        for vk in [0x70_u32, 0x7B, 0x86, 0xB0, 0xE5] {
            let (mut runtime, _recorded) = typed_fixed_runtime(bijoy_fixed_session());
            for (key_vk, shift) in [
                (b'F' as u32, true),
                (b'F' as u32, false),
                (b'M' as u32, false),
            ] {
                type_fixed(&mut runtime, key_vk, shift);
            }
            assert!(
                runtime.suggestion.is_some(),
                "fixed card is up before {vk:#x}"
            );
            let key = HookKey {
                vk,
                scan: 0,
                flags: 0,
                extra_info: 0,
            };
            assert_eq!(
                runtime.handle_with_keyboard(key, &[0u8; 256], KeyboardState::default()),
                HookOutcome::Pass,
                "host-only key {vk:#x} must reach the host"
            );
            assert!(
                runtime
                    .session
                    .fixed_word()
                    .is_none_or(|word| word.is_empty()),
                "host-only key {vk:#x} drops the fixed word buffer"
            );
            assert!(
                runtime.displayed.is_empty(),
                "{vk:#x}: nothing left on screen"
            );
            assert!(runtime.suggestion.is_none(), "{vk:#x}: the card is hidden");
            assert_eq!(
                runtime.swallow_up, None,
                "{vk:#x}: the key-up is not swallowed"
            );
        }

        // Phonetic layout: the same class of key commits the open composition,
        // hides the card and passes through instead of swallowing the key.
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
        assert!(
            runtime.session.is_composing(),
            "phonetic composition is open"
        );
        assert!(runtime.suggestion.is_some(), "phonetic card is up");
        let key = HookKey {
            vk: 0x70, // F1
            scan: 0,
            flags: 0,
            extra_info: 0,
        };
        assert_eq!(
            runtime.handle_with_keyboard(key, &[0u8; 256], KeyboardState::default()),
            HookOutcome::Pass,
            "F1 must reach the host"
        );
        assert!(
            !runtime.session.is_composing(),
            "F1 ends the phonetic composition"
        );
        assert!(runtime.displayed.is_empty(), "F1 clears the shown preview");
        assert!(runtime.suggestion.is_none(), "F1 hides the candidate card");
        assert_eq!(runtime.swallow_up, None, "F1's key-up is not swallowed");
    }

    #[test]
    fn a_candidate_commit_replaces_the_whole_prefix_in_unicode_and_ansi() {
        let _host = HOST_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let candidate = "আমার";
        for mode in [OutputMode::Unicode, OutputMode::Ansi] {
            let mut session = bijoy_fixed_session();
            session.set_mode(mode);
            let (mut runtime, _recorded) = typed_fixed_runtime(session);
            for (vk, shift) in [
                (b'F' as u32, true),
                (b'F' as u32, false),
                (b'M' as u32, false),
            ] {
                type_fixed(&mut runtime, vk, shift);
            }
            let prefix = runtime
                .session
                .fixed_word()
                .filter(|word| !word.is_empty())
                .expect("a fixed word in progress");
            assert_eq!(prefix, "আম", "{mode:?}");
            let displayed = runtime.displayed.clone();
            assert_eq!(
                displayed,
                rendered_word(&runtime.session, &prefix),
                "{mode:?}: what the document shows is the rendered prefix"
            );
            assert!(
                !displayed.is_empty(),
                "{mode:?}: there is a prefix to erase"
            );

            let plan = candidate_commit_plan(&runtime.session, &displayed, candidate, "")
                .expect("committing a different word replaces the document text");
            assert_eq!(
                plan.backspaces,
                candidates::grapheme_clusters(&displayed),
                "{mode:?}: the eraser covers every cluster of the shown prefix"
            );
            let expected_insert = rendered_word(&runtime.session, candidate);
            assert_eq!(
                plan.units,
                expected_insert.encode_utf16().collect::<Vec<_>>(),
                "{mode:?}: the candidate is inserted in the session's output mode"
            );
            assert!(!plan.pass_to_host, "{mode:?}: the click is fully handled");
            if mode == OutputMode::Ansi {
                assert_ne!(
                    plan.units,
                    candidate.encode_utf16().collect::<Vec<_>>(),
                    "ANSI commits mapped glyphs, not the Unicode word"
                );
            } else {
                assert_eq!(
                    plan.units,
                    candidate.encode_utf16().collect::<Vec<_>>(),
                    "Unicode commits the word unchanged"
                );
            }

            // Committing the word already on screen injects nothing.
            assert!(
                candidate_commit_plan(&runtime.session, &displayed, &prefix, "").is_none(),
                "{mode:?}: an unchanged word needs no replacement"
            );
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
