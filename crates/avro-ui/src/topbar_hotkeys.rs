//! Global Avro hotkeys through a low-level Windows keyboard hook.
//!
//! The original (`Units/KeyboardHook.pas`) matches its configured hotkeys in a
//! `WH_KEYBOARD_LL` hook rather than with `RegisterHotKey`. That is what lets a
//! bare `F12` or a combination with the Windows key work at all, and it is why
//! the same rules are used here. The hook is installed on the UI thread, so its
//! callback runs on that thread; matched actions are queued to a Slint timer so
//! the UI is never changed from inside the hook callback itself.
//!
//! Off Windows, and in unit tests, [`install`] answers `false` and the pure
//! matching rules are still exercised.

use std::rc::Rc;

use crate::hotkey::{self, Hotkey};
use crate::settings_file::AvroSettingsState;

/// What a configured hotkey asks the running shell to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    /// Toggle Bangla/English keyboard mode.
    ModeSwitch,
    /// Toggle Unicode/ANSI output.
    OutputToggle,
    /// Launch the spell checker.
    SpellChecker,
    /// Launch the text converter.
    TextConverter,
    /// Cycle or pick the active keyboard layout.
    LayoutSwitch,
    /// Ctrl+Alt+V: switch to Bangla Unicode mode.
    UnicodeMode,
    /// Ctrl+Alt+B: switch to Bangla ANSI mode.
    AnsiMode,
}

/// Turns the saved options into the hook's ordered binding list.
///
/// Order matters and matches the original's `MatchConfiguredHotkey`: mode,
/// output, spell checker, text converter, layout switcher, and only then the
/// two optional Ctrl+Alt+V/B special toggles.
pub(crate) fn bindings_from_options(options: &AvroSettingsState) -> Vec<(Hotkey, HotkeyAction)> {
    let mut bindings = Vec::new();
    let mut add = |setting: &str, action: HotkeyAction| {
        if let Some(hotkey) = hotkey::parse_setting(setting) {
            bindings.push((hotkey, action));
        }
    };
    add(&options.hotkey_mode_switch, HotkeyAction::ModeSwitch);
    add(&options.hotkey_output_toggle, HotkeyAction::OutputToggle);
    add(&options.hotkey_spell_checker, HotkeyAction::SpellChecker);
    add(&options.hotkey_text_converter, HotkeyAction::TextConverter);
    add(&options.hotkey_layout_switcher, HotkeyAction::LayoutSwitch);
    if options.enable_ctrl_alt_v_unicode {
        bindings.push((
            Hotkey {
                ctrl: true,
                shift: false,
                alt: true,
                win: false,
                key: 0x56,
            },
            HotkeyAction::UnicodeMode,
        ));
    }
    if options.enable_ctrl_alt_b_ansi {
        bindings.push((
            Hotkey {
                ctrl: true,
                shift: false,
                alt: true,
                win: false,
                key: 0x42,
            },
            HotkeyAction::AnsiMode,
        ));
    }
    bindings
}

/// The first binding whose key and modifier mask match exactly.
pub(crate) fn matching_action(
    bindings: &[(Hotkey, HotkeyAction)],
    vk: u16,
    modifiers: u8,
) -> Option<HotkeyAction> {
    bindings
        .iter()
        .find(|(binding, _)| binding.matches(vk, modifiers))
        .map(|(_, action)| *action)
}

/// Updates the hotkeys the hook watches. Safe to call before [`install`].
pub fn update_bindings(options: &AvroSettingsState) {
    imp::update_bindings(bindings_from_options(options));
}

/// Installs the hook and sets the action handler.
///
/// Must run on the thread that owns the UI message loop. Returns whether the
/// hook was installed (or was already installed).
pub fn install<F>(on_action: F) -> bool
where
    F: Fn(HotkeyAction) + 'static,
{
    imp::install(on_action)
}

/// Suspends hotkey firing while the Settings dialog is capturing a new key.
pub fn set_suspended(suspended: bool) {
    imp::set_suspended(suspended);
}

/// Starts the original's hotkey capture session in the hook.
///
/// While capture is active every key and modifier event is swallowed, the
/// held modifiers are reported through `on_preview` (`"Ctrl + Alt + "`), and
/// a finished gesture is reported through `on_commit` (`""` for Esc restore,
/// `"None"` to clear, or `"Ctrl + Alt + T"`).
pub fn begin_capture<P, C>(on_preview: P, on_commit: C)
where
    P: Fn(String) + 'static,
    C: Fn(String) + 'static,
{
    imp::begin_capture(Rc::new(on_preview), Rc::new(on_commit));
}

/// Ends the capture session and lets keys through again.
pub fn end_capture() {
    imp::end_capture();
}

/// Lets keys reach a native dialog shown by the capture commit (the conflict
/// prompt) while the session itself stays armed.
pub fn set_capture_paused(paused: bool) {
    imp::set_capture_paused(paused);
}

/// The unchanged modifier-key part of `KBDLLHOOKSTRUCT.vkCode`.
#[cfg(any(windows, test))]
fn modifier_bit(vk: u32) -> Option<u8> {
    hotkey::modifier_bit(vk)
}

#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
mod imp {
    use std::cell::RefCell;
    use std::collections::{HashSet, VecDeque};
    use std::rc::Rc;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::time::Duration;

    use super::{Hotkey, HotkeyAction, matching_action, modifier_bit};
    use crate::hotkey::{self, CaptureAction, CaptureState, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};

    enum Queued {
        Action(HotkeyAction),
        Capture { epoch: u64, action: CaptureAction },
    }

    #[derive(Default)]
    struct QueueState {
        pending: VecDeque<Queued>,
        timer_running: bool,
    }

    const WH_KEYBOARD_LL: i32 = 13;
    const HC_ACTION: i32 = 0;
    const WM_KEYDOWN: usize = 0x0100;
    const WM_KEYUP: usize = 0x0101;
    const WM_SYSKEYDOWN: usize = 0x0104;
    const WM_SYSKEYUP: usize = 0x0105;
    const LLKHF_EXTENDED: u32 = 0x01;
    const LLKHF_INJECTED: u32 = 0x10;

    /// The installed hook handle, so a second [`install`] is a no-op.
    static HOOK: AtomicIsize = AtomicIsize::new(0);

    #[repr(C)]
    struct KbdLlHookStruct {
        vk_code: u32,
        scan_code: u32,
        flags: u32,
        time: u32,
        extra_info: usize,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetWindowsHookExW(
            hook: i32,
            procedure: Option<unsafe extern "system" fn(i32, usize, isize) -> isize>,
            module: isize,
            thread_id: u32,
        ) -> isize;
        fn CallNextHookEx(hook: isize, code: i32, wparam: usize, lparam: isize) -> isize;
        fn GetAsyncKeyState(key: i32) -> i16;
    }

    struct HookState {
        bindings: Vec<(Hotkey, HotkeyAction)>,
        suspended: bool,
        /// Modifier bits seen by the hook, including presses GetAsyncKeyState
        /// has not caught up with yet.
        tracked: u8,
        /// Main keys whose repeat and key-up belong to a fired hotkey.
        swallowed: HashSet<u16>,
        callback: Option<Rc<dyn Fn(HotkeyAction)>>,
        queue: Rc<RefCell<QueueState>>,
        /// Capture session owned by the focused hotkey field.
        capture: Option<CaptureState>,
        /// Bumped on every begin/end so stale queued capture events are ignored.
        capture_epoch: u64,
        capture_preview: Option<Rc<dyn Fn(String)>>,
        capture_commit: Option<Rc<dyn Fn(String)>>,
        /// True while a native conflict prompt is up.
        capture_paused: bool,
    }

    impl Default for HookState {
        fn default() -> Self {
            Self {
                bindings: Vec::new(),
                suspended: false,
                tracked: 0,
                swallowed: HashSet::new(),
                callback: None,
                queue: Rc::new(RefCell::new(QueueState::default())),
                capture: None,
                capture_epoch: 0,
                capture_preview: None,
                capture_commit: None,
                capture_paused: false,
            }
        }
    }

    thread_local! {
        static STATE: RefCell<HookState> = RefCell::new(HookState::default());
    }

    /// The hardware state of the four modifier families.
    fn async_modifiers() -> u8 {
        let down = |key: i32| -> bool {
            // SAFETY: `GetAsyncKeyState` accepts any virtual-key code.
            (unsafe { GetAsyncKeyState(key) } as u16 & 0x8000) != 0
        };
        let mut mask = 0;
        if down(0x11) {
            mask |= MOD_CTRL;
        }
        if down(0x10) {
            mask |= MOD_SHIFT;
        }
        if down(0x12) {
            mask |= MOD_ALT;
        }
        if down(0x5B) || down(0x5C) {
            mask |= MOD_WIN;
        }
        mask
    }

    fn drain_actions() {
        let queue = STATE.with(|state| {
            let state = state.borrow();
            state.queue.borrow_mut().timer_running = false;
            Rc::clone(&state.queue)
        });
        let events: Vec<Queued> = queue.borrow_mut().pending.drain(..).collect();
        for event in events {
            match event {
                Queued::Action(action) => {
                    let callback = STATE.with(|state| state.borrow().callback.clone());
                    if let Some(callback) = callback {
                        callback(action);
                    }
                }
                Queued::Capture { epoch, action } => {
                    let handlers = STATE.with(|state| {
                        let state = state.borrow();
                        if state.capture_epoch != epoch || state.capture.is_none() {
                            return None;
                        }
                        Some((state.capture_preview.clone(), state.capture_commit.clone()))
                    });
                    if let Some((preview, commit)) = handlers {
                        match action {
                            CaptureAction::Preview(text) => {
                                if let Some(preview) = preview {
                                    preview(text);
                                }
                            }
                            CaptureAction::Commit(text) => {
                                if let Some(commit) = commit {
                                    commit(text);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn queue_event(event: Queued) {
        let queue = STATE.with(|state| Rc::clone(&state.borrow().queue));
        {
            let mut queue = queue.borrow_mut();
            queue.pending.push_back(event);
            if queue.timer_running {
                return;
            }
            queue.timer_running = true;
        }
        slint::Timer::single_shot(Duration::from_millis(1), drain_actions);
    }

    fn queue_action(action: HotkeyAction) {
        queue_event(Queued::Action(action));
    }

    fn queue_capture(epoch: u64, action: CaptureAction) {
        queue_event(Queued::Capture { epoch, action });
    }

    /// Handles one key event; returns whether the hook swallowed it.
    fn handle_key(raw_vk: u32, scan_code: u32, extended: bool, down: bool, up: bool) -> bool {
        let had_modifier = STATE.with(|state| state.borrow().tracked != 0);
        if let Some(bit) = modifier_bit(raw_vk) {
            // The synthetic Shift release/restore Windows sends around a numpad
            // key has a scan code above 0xFF; it must not clear the tracker.
            let synthetic = scan_code & 0xFF00 != 0;
            if !synthetic {
                STATE.with(|state| {
                    let mut state = state.borrow_mut();
                    if down {
                        state.tracked |= bit;
                    } else if up {
                        state.tracked &= !bit;
                    }
                });
            }
        }

        let vk = hotkey::normalize_hotkey_vk(raw_vk, scan_code, extended);

        // Hotkey capture owns the keyboard the same way the original's
        // LLHookBody does: every modifier and main key event is swallowed and
        // fed to the capture state machine, before configured hotkeys run.
        let capture = STATE.with(|state| {
            let mut state = state.borrow_mut();
            let paused = state.capture_paused;
            let tracked = state.tracked;
            let epoch = state.capture_epoch;
            let Some(session) = state.capture.as_mut() else {
                return None;
            };
            if paused {
                return Some((false, None));
            }
            if !down && !up {
                return Some((false, None));
            }
            let actions = session.handle_key(vk, had_modifier, tracked, down, up);
            Some((true, Some((epoch, actions))))
        });
        if let Some((swallow, queued)) = capture {
            if let Some((epoch, actions)) = queued {
                for action in actions {
                    queue_capture(epoch, action);
                }
            }
            return swallow;
        }

        if modifier_bit(raw_vk).is_some() {
            return false;
        }

        if down {
            let (held, action) = STATE.with(|state| {
                let state = state.borrow();
                // Auto-repeat sends more key-downs before the key-up. Swallow
                // them without firing the action again.
                if state.swallowed.contains(&vk) {
                    return (true, None);
                }
                if state.suspended || state.capture_paused {
                    return (false, None);
                }
                let modifiers = state.tracked | async_modifiers();
                (false, matching_action(&state.bindings, vk, modifiers))
            });
            if held {
                return true;
            }
            if let Some(action) = action {
                STATE.with(|state| {
                    state.borrow_mut().swallowed.insert(vk);
                });
                queue_action(action);
                return true;
            }
            false
        } else if up {
            STATE.with(|state| state.borrow_mut().swallowed.remove(&vk))
        } else {
            false
        }
    }

    /// The low-level keyboard hook procedure.
    ///
    /// # Safety
    ///
    /// Called by Windows with a valid `lparam` when `code == HC_ACTION`.
    unsafe extern "system" fn hook_proc(code: i32, wparam: usize, lparam: isize) -> isize {
        if code == HC_ACTION && lparam != 0 {
            // SAFETY: the hook documentation guarantees `lparam` points at a
            // live `KBDLLHOOKSTRUCT` for the duration of the callback.
            let keyboard = unsafe { &*(lparam as *const KbdLlHookStruct) };
            if keyboard.flags & LLKHF_INJECTED == 0 && keyboard.vk_code != 0xE7 {
                let down = wparam == WM_KEYDOWN || wparam == WM_SYSKEYDOWN;
                let up = wparam == WM_KEYUP || wparam == WM_SYSKEYUP;
                let extended = keyboard.flags & LLKHF_EXTENDED != 0;
                if handle_key(keyboard.vk_code, keyboard.scan_code, extended, down, up) {
                    return 1;
                }
            }
        }
        // SAFETY: forwarding to the next hook in the chain.
        let hook = HOOK.load(Ordering::Relaxed);
        unsafe { CallNextHookEx(hook, code, wparam, lparam) }
    }

    /// See [`super::update_bindings`].
    pub(super) fn update_bindings(bindings: Vec<(Hotkey, HotkeyAction)>) {
        STATE.with(|state| state.borrow_mut().bindings = bindings);
    }

    /// See [`super::set_suspended`].
    pub(super) fn set_suspended(suspended: bool) {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.suspended = suspended;
            if suspended {
                state.swallowed.clear();
            }
        });
    }

    /// See [`super::begin_capture`].
    pub(super) fn begin_capture(
        on_preview: Rc<dyn Fn(String)>,
        on_commit: Rc<dyn Fn(String)>,
    ) {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.capture = Some(CaptureState::new());
            state.capture_epoch = state.capture_epoch.wrapping_add(1);
            state.capture_preview = Some(on_preview);
            state.capture_commit = Some(on_commit);
            state.capture_paused = false;
            state.swallowed.clear();
        });
    }

    /// See [`super::end_capture`].
    pub(super) fn end_capture() {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.capture = None;
            state.capture_preview = None;
            state.capture_commit = None;
            state.capture_paused = false;
            state.capture_epoch = state.capture_epoch.wrapping_add(1);
        });
    }

    /// See [`super::set_capture_paused`].
    pub(super) fn set_capture_paused(paused: bool) {
        STATE.with(|state| state.borrow_mut().capture_paused = paused);
    }

    /// See [`super::install`].
    pub(super) fn install<F>(on_action: F) -> bool
    where
        F: Fn(HotkeyAction) + 'static,
    {
        if HOOK.load(Ordering::Relaxed) != 0 {
            STATE.with(|state| {
                state.borrow_mut().callback = Some(Rc::new(on_action));
            });
            return true;
        }
        // A headless test process has no message loop to service a low-level
        // hook, and installing one would leak into the developer's keyboard.
        #[cfg(test)]
        {
            let _ = on_action;
            false
        }
        #[cfg(not(test))]
        {
            // SAFETY: `hook_proc` lives for the process and a thread-local hook
            // needs no module handle.
            let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), 0, 0) };
            if hook == 0 {
                return false;
            }
            STATE.with(|state| {
                state.borrow_mut().callback = Some(Rc::new(on_action));
            });
            HOOK.store(hook, Ordering::Relaxed);
            true
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::rc::Rc;

    use super::{Hotkey, HotkeyAction};

    pub(super) fn update_bindings(_bindings: Vec<(Hotkey, HotkeyAction)>) {}

    pub(super) fn set_suspended(_suspended: bool) {}

    pub(super) fn begin_capture(_on_preview: Rc<dyn Fn(String)>, _on_commit: Rc<dyn Fn(String)>) {}

    pub(super) fn end_capture() {}

    pub(super) fn set_capture_paused(_paused: bool) {}

    pub(super) fn install<F>(_on_action: F) -> bool
    where
        F: Fn(HotkeyAction) + 'static,
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::{MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};

    #[test]
    fn default_bindings_match_the_documented_keys() {
        let options = AvroSettingsState::default();
        let bindings = bindings_from_options(&options);
        let pairs: Vec<(u16, u8, HotkeyAction)> = bindings
            .iter()
            .map(|(hotkey, action)| (hotkey.key, hotkey.modifier_mask(), *action))
            .collect();
        assert_eq!(
            pairs,
            [
                (0x78, 0, HotkeyAction::ModeSwitch),   // F9
                (0x77, 0, HotkeyAction::OutputToggle), // F8
                (0x76, 0, HotkeyAction::SpellChecker), // F7
                (0x54, MOD_CTRL | MOD_ALT, HotkeyAction::TextConverter),
                (0x4C, MOD_CTRL | MOD_ALT, HotkeyAction::LayoutSwitch),
                (0x56, MOD_CTRL | MOD_ALT, HotkeyAction::UnicodeMode),
            ]
        );
    }

    #[test]
    fn ctrl_alt_b_is_bound_only_when_enabled_and_custom_keys_are_used() {
        let options = AvroSettingsState {
            enable_ctrl_alt_v_unicode: false,
            enable_ctrl_alt_b_ansi: true,
            hotkey_mode_switch: String::from("SHIFT+F12"),
            ..AvroSettingsState::default()
        };
        let bindings = bindings_from_options(&options);
        assert_eq!(
            matching_action(&bindings, 0x7B, MOD_SHIFT),
            Some(HotkeyAction::ModeSwitch)
        );
        assert_eq!(matching_action(&bindings, 0x56, MOD_CTRL | MOD_ALT), None);
        assert_eq!(
            matching_action(&bindings, 0x42, MOD_CTRL | MOD_ALT),
            Some(HotkeyAction::AnsiMode)
        );
        assert_eq!(matching_action(&bindings, 0x78, 0), None, "F9 was replaced");
    }

    #[test]
    fn matching_is_exact_and_ignores_none_settings() {
        let options = AvroSettingsState {
            hotkey_layout_switcher: String::new(),
            ..AvroSettingsState::default()
        };
        let bindings = bindings_from_options(&options);
        assert_eq!(matching_action(&bindings, 0x4C, MOD_CTRL | MOD_ALT), None);
        assert_eq!(
            matching_action(&bindings, 0x54, MOD_CTRL | MOD_ALT | MOD_SHIFT),
            None
        );
        assert_eq!(
            matching_action(&bindings, 0x54, MOD_CTRL | MOD_ALT),
            Some(HotkeyAction::TextConverter)
        );
    }

    #[test]
    fn modifier_key_codes_map_to_the_four_families() {
        assert_eq!(modifier_bit(0x11), Some(MOD_CTRL));
        assert_eq!(modifier_bit(0xA3), Some(MOD_CTRL));
        assert_eq!(modifier_bit(0x10), Some(MOD_SHIFT));
        assert_eq!(modifier_bit(0xA0), Some(MOD_SHIFT));
        assert_eq!(modifier_bit(0x12), Some(MOD_ALT));
        assert_eq!(modifier_bit(0x5B), Some(MOD_WIN));
        assert_eq!(modifier_bit(0x5C), Some(MOD_WIN));
        assert_eq!(modifier_bit(0x41), None);
    }
}
