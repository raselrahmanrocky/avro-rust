//! Global Avro hotkeys through a low-level Windows keyboard hook.
//!
//! The original (`Units/KeyboardHook.pas`) matches its configured hotkeys in a
//! `WH_KEYBOARD_LL` hook rather than with `RegisterHotKey`. That is what lets a
//! bare `F12` or a combination with the Windows key work at all, and it is why
//! the same rules are used here. The hook runs on its own message-pumping thread
//! so its callback is never delayed by UI work; matched actions are queued to
//! the Slint event loop so the UI is never changed from inside the hook callback
//! itself.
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
    /// Ctrl+Alt+V: toggle between Bangla Unicode mode and English.
    UnicodeMode,
    /// Ctrl+Alt+B: toggle between Bangla ANSI mode and English.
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

/// Whether the low-level hotkey hook has been installed.
pub fn is_installed() -> bool {
    imp::is_installed()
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
    use std::sync::atomic::{AtomicIsize, AtomicU32, AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock, mpsc};
    use std::time::{Duration, Instant};

    use super::{Hotkey, HotkeyAction, matching_action, modifier_bit};
    use crate::hotkey::{self, CaptureAction, CaptureState, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN};

    enum Queued {
        Action(HotkeyAction),
        Capture { epoch: u64, action: CaptureAction },
    }

    const WH_KEYBOARD_LL: i32 = 13;
    const HC_ACTION: i32 = 0;
    const WM_KEYDOWN: usize = 0x0100;
    const WM_KEYUP: usize = 0x0101;
    const WM_SYSKEYDOWN: usize = 0x0104;
    const WM_SYSKEYUP: usize = 0x0105;
    const LLKHF_EXTENDED: u32 = 0x01;
    const AVRO_INJECTED_TAG: usize = 0x4F52_5641;
    const WATCHDOG_INTERVAL: Duration = Duration::from_secs(15);
    const WM_APP_REFRESH: u32 = 0x8000 + 1;
    const RIDEV_REMOVE: u32 = 0x0000_0001;
    const HID_USAGE_PAGE_GENERIC: u16 = 0x01;
    const HID_USAGE_GENERIC_KEYBOARD: u16 = 0x06;

    /// The installed hook handle, so a second [`install`] is a no-op.
    static HOOK: AtomicIsize = AtomicIsize::new(0);
    /// Thread id of the dedicated hook thread that pumps its own messages.
    static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);
    /// Bumped after every hook refresh so callers can wait for precedence.
    static REFRESH_SEQ: AtomicU64 = AtomicU64::new(0);
    static DATA: OnceLock<Mutex<HookData>> = OnceLock::new();
    static UI_QUEUE: OnceLock<Mutex<UiQueue>> = OnceLock::new();

    #[repr(C)]
    struct KbdLlHookStruct {
        vk_code: u32,
        scan_code: u32,
        flags: u32,
        time: u32,
        extra_info: usize,
    }

    #[repr(C)]
    struct WinMsg {
        hwnd: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
    }

    #[repr(C)]
    struct RawInputDevice {
        usage_page: u16,
        usage: u16,
        flags: u32,
        target: isize,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterRawInputDevices(devices: *const RawInputDevice, count: u32, size: u32) -> i32;
        fn SetWindowsHookExW(
            hook: i32,
            procedure: Option<unsafe extern "system" fn(i32, usize, isize) -> isize>,
            module: isize,
            thread_id: u32,
        ) -> isize;
        fn UnhookWindowsHookEx(hook: isize) -> i32;
        fn CallNextHookEx(hook: isize, code: i32, wparam: usize, lparam: isize) -> isize;
        fn GetAsyncKeyState(key: i32) -> i16;
        #[allow(clashing_extern_declarations)]
        fn GetMessageW(msg: *mut WinMsg, hwnd: isize, min: u32, max: u32) -> i32;
        fn PeekMessageW(msg: *mut WinMsg, hwnd: isize, min: u32, max: u32, remove: u32) -> i32;
        fn PostThreadMessageW(thread_id: u32, msg: u32, wparam: usize, lparam: isize) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    #[derive(Default)]
    struct HookData {
        bindings: Vec<(Hotkey, HotkeyAction)>,
        suspended: bool,
        /// Modifier bits seen by the hook, including presses GetAsyncKeyState
        /// has not caught up with yet.
        tracked: u8,
        /// Main keys whose repeat and key-up belong to a fired hotkey.
        swallowed: HashSet<u16>,
        /// Capture session owned by the focused hotkey field.
        capture: Option<CaptureState>,
        /// Bumped on every begin/end so stale queued capture events are ignored.
        capture_epoch: u64,
        /// True while a native conflict prompt is up.
        capture_paused: bool,
    }

    #[derive(Default)]
    struct UiQueue {
        pending: VecDeque<Queued>,
        scheduled: bool,
    }

    #[derive(Default)]
    struct UiState {
        callback: Option<Rc<dyn Fn(HotkeyAction)>>,
        capture_preview: Option<Rc<dyn Fn(String)>>,
        capture_commit: Option<Rc<dyn Fn(String)>>,
    }

    fn data() -> &'static Mutex<HookData> {
        DATA.get_or_init(|| Mutex::new(HookData::default()))
    }

    fn ui_queue() -> &'static Mutex<UiQueue> {
        UI_QUEUE.get_or_init(|| Mutex::new(UiQueue::default()))
    }

    thread_local! {
        static UI_STATE: RefCell<UiState> = RefCell::new(UiState::default());
    }

    /// Drops the raw keyboard registration winit installs for its event loop.
    /// While a foreground window belongs to a process that both reads raw
    /// keyboard input and owns a `WH_KEYBOARD_LL` hook, Windows stops calling
    /// every low-level keyboard hook in the session, including ours.
    fn remove_raw_keyboard_input() {
        let device = RawInputDevice {
            usage_page: HID_USAGE_PAGE_GENERIC,
            usage: HID_USAGE_GENERIC_KEYBOARD,
            flags: RIDEV_REMOVE,
            target: 0,
        };
        // SAFETY: `device` is a live RAWINPUTDEVICE and RIDEV_REMOVE takes no target.
        let _ = unsafe {
            RegisterRawInputDevices(&device, 1, std::mem::size_of::<RawInputDevice>() as u32)
        };
    }

    fn install_raw_hook() -> isize {
        // SAFETY: `hook_proc` lives for the process and a low-level hook runs
        // in the installing thread without needing a module handle.
        unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), 0, 0) }
    }

    /// Installs a fresh hook ahead of every other hook in the chain, then drops
    /// the previous handle. This restores precedence if another application
    /// installed or reinstalled its low-level hook after Avro started.
    fn refresh_hook() -> bool {
        let fresh = install_raw_hook();
        if fresh == 0 {
            return false;
        }
        let previous = HOOK.swap(fresh, Ordering::AcqRel);
        if previous != 0 && previous != fresh {
            // SAFETY: `previous` came from SetWindowsHookExW and is removed once.
            let _ = unsafe { UnhookWindowsHookEx(previous) };
        }
        REFRESH_SEQ.fetch_add(1, Ordering::AcqRel);
        true
    }

    fn hook_thread_main(ready: mpsc::Sender<isize>) {
        let mut msg = unsafe { std::mem::zeroed::<WinMsg>() };
        // SAFETY: `msg` is valid storage; PM_NOREMOVE just creates this
        // thread's message queue so PostThreadMessageW can reach it.
        unsafe { PeekMessageW(&mut msg, 0, 0, 0, 0) };
        let tid = unsafe { GetCurrentThreadId() };
        HOOK_THREAD.store(tid, Ordering::Release);
        let hook = install_raw_hook();
        if hook == 0 {
            HOOK_THREAD.store(0, Ordering::Release);
            let _ = ready.send(0);
            return;
        }
        HOOK.store(hook, Ordering::Release);
        let _ = ready.send(hook);
        loop {
            // SAFETY: `msg` is owned by this thread and GetMessageW pumps the
            // hook delivery messages delivered to this thread.
            let result = unsafe { GetMessageW(&mut msg, 0, 0, 0) };
            if result <= 0 {
                break;
            }
            if msg.message == WM_APP_REFRESH {
                let _ = refresh_hook();
            }
        }
        let hook = HOOK.swap(0, Ordering::AcqRel);
        if hook != 0 {
            // SAFETY: `hook` came from SetWindowsHookExW on this thread.
            let _ = unsafe { UnhookWindowsHookEx(hook) };
        }
        HOOK_THREAD.store(0, Ordering::Release);
    }

    fn install_hook_thread() -> isize {
        let (ready_tx, ready_rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name(String::from("avro-hotkey-hook"))
            .spawn(move || hook_thread_main(ready_tx));
        if spawned.is_err() {
            return 0;
        }
        ready_rx.recv_timeout(Duration::from_secs(2)).unwrap_or(0)
    }

    /// Asks the hook thread to reinstall its hook at the head of the chain.
    /// When `sync` is set, waits briefly until the refresh has happened.
    fn request_refresh(sync: bool) -> bool {
        if HOOK.load(Ordering::Acquire) == 0 {
            return false;
        }
        let tid = HOOK_THREAD.load(Ordering::Acquire);
        if tid == 0 {
            return false;
        }
        let before = REFRESH_SEQ.load(Ordering::Acquire);
        // SAFETY: the hook thread created its message queue before publishing
        // `HOOK_THREAD` and keeps pumping it until the process exits.
        if unsafe { PostThreadMessageW(tid, WM_APP_REFRESH, 0, 0) } == 0 {
            return false;
        }
        if !sync {
            return true;
        }
        let deadline = Instant::now() + Duration::from_millis(500);
        while REFRESH_SEQ.load(Ordering::Acquire) == before {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }

    fn arm_watchdog() {
        slint::Timer::single_shot(WATCHDOG_INTERVAL, || {
            if HOOK.load(Ordering::Acquire) != 0 {
                let _ = request_refresh(false);
            }
            if HOOK.load(Ordering::Acquire) != 0 {
                arm_watchdog();
            }
        });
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
        let events: Vec<Queued> = {
            let mut queue = ui_queue().lock().unwrap();
            queue.scheduled = false;
            queue.pending.drain(..).collect()
        };
        for event in events {
            match event {
                Queued::Action(action) => {
                    let callback = UI_STATE.with(|state| state.borrow().callback.clone());
                    if let Some(callback) = callback {
                        callback(action);
                    }
                }
                Queued::Capture { epoch, action } => {
                    let (live, state_epoch) = {
                        let data = data().lock().unwrap();
                        (data.capture.is_some(), data.capture_epoch)
                    };
                    if !live || state_epoch != epoch {
                        continue;
                    }
                    let handlers = UI_STATE.with(|state| {
                        let state = state.borrow();
                        (state.capture_preview.clone(), state.capture_commit.clone())
                    });
                    match action {
                        CaptureAction::Preview(text) => {
                            if let Some(preview) = handlers.0 {
                                preview(text);
                            }
                        }
                        CaptureAction::Commit(text) => {
                            if let Some(commit) = handlers.1 {
                                commit(text);
                            }
                        }
                    }
                }
            }
        }
    }

    fn queue_event(event: Queued) {
        let schedule = {
            let mut queue = ui_queue().lock().unwrap();
            queue.pending.push_back(event);
            if queue.scheduled {
                false
            } else {
                queue.scheduled = true;
                true
            }
        };
        if !schedule {
            return;
        }
        if slint::invoke_from_event_loop(drain_actions).is_err() {
            ui_queue().lock().unwrap().scheduled = false;
        }
    }

    fn queue_action(action: HotkeyAction) {
        queue_event(Queued::Action(action));
    }

    fn queue_capture(epoch: u64, action: CaptureAction) {
        queue_event(Queued::Capture { epoch, action });
    }

    /// Handles one key event; returns whether the hook swallowed it.
    fn handle_key(raw_vk: u32, scan_code: u32, extended: bool, down: bool, up: bool) -> bool {
        let vk = hotkey::normalize_hotkey_vk(raw_vk, scan_code, extended);
        let mut capture: Option<(u64, Vec<CaptureAction>)> = None;
        let mut fired: Option<HotkeyAction> = None;
        let swallow;
        {
            let mut data = data().lock().unwrap();
            let had_modifier = data.tracked != 0;
            if let Some(bit) = modifier_bit(raw_vk) {
                // The synthetic Shift release/restore Windows sends around a
                // numpad key has a scan code above 0xFF; it must not clear the
                // tracker.
                let synthetic = scan_code & 0xFF00 != 0;
                if !synthetic {
                    if down {
                        data.tracked |= bit;
                    } else if up {
                        data.tracked &= !bit;
                    }
                }
            }

            // Hotkey capture owns the keyboard the same way the original's
            // LLHookBody does: every modifier and main key event is swallowed
            // and fed to the capture state machine, before configured hotkeys run.
            if data.capture.is_some() {
                let paused = data.capture_paused;
                let tracked = data.tracked;
                let epoch = data.capture_epoch;
                if paused || (!down && !up) {
                    swallow = false;
                } else {
                    let actions = data.capture.as_mut().unwrap().handle_key(
                        vk,
                        had_modifier,
                        tracked,
                        down,
                        up,
                    );
                    capture = Some((epoch, actions));
                    swallow = true;
                }
            } else if modifier_bit(raw_vk).is_some() {
                swallow = false;
            } else if down {
                // Auto-repeat sends more key-downs before the key-up. Swallow
                // them without firing the action again.
                if data.swallowed.contains(&vk) {
                    swallow = true;
                } else if data.suspended || data.capture_paused {
                    swallow = false;
                } else {
                    let modifiers = data.tracked | async_modifiers();
                    if let Some(action) = matching_action(&data.bindings, vk, modifiers) {
                        data.swallowed.insert(vk);
                        fired = Some(action);
                        swallow = true;
                    } else {
                        swallow = false;
                    }
                }
            } else if up {
                swallow = data.swallowed.remove(&vk);
            } else {
                swallow = false;
            }
        }

        if let Some((epoch, actions)) = capture {
            for action in actions {
                queue_capture(epoch, action);
            }
        } else if let Some(action) = fired {
            queue_action(action);
        }
        swallow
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
            // Only Avro's own synthetic output is ignored; keys injected by
            // another tool (On-Screen Keyboard, macros, accessibility input)
            // remain real hotkey input and can be captured or fired.
            if keyboard.vk_code != 0xE7 && keyboard.extra_info != AVRO_INJECTED_TAG {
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
        data().lock().unwrap().bindings = bindings;
        if HOOK.load(Ordering::Acquire) != 0 {
            let _ = request_refresh(true);
        }
    }

    /// See [`super::set_suspended`].
    pub(super) fn set_suspended(suspended: bool) {
        let mut data = data().lock().unwrap();
        data.suspended = suspended;
        if suspended {
            data.swallowed.clear();
        }
    }

    /// See [`super::is_installed`].
    pub(super) fn is_installed() -> bool {
        HOOK.load(Ordering::Relaxed) != 0
    }

    /// See [`super::begin_capture`].
    pub(super) fn begin_capture(on_preview: Rc<dyn Fn(String)>, on_commit: Rc<dyn Fn(String)>) {
        remove_raw_keyboard_input();
        let tracked = async_modifiers();
        UI_STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.capture_preview = Some(on_preview);
            state.capture_commit = Some(on_commit);
        });
        {
            let mut data = data().lock().unwrap();
            data.capture = Some(CaptureState::new());
            data.capture_epoch = data.capture_epoch.wrapping_add(1);
            data.capture_paused = false;
            // A modifier released before capture began never reached the hook
            // as a tracked key-up; resync from the live keyboard so the first
            // combination is not prefixed with a stale Shift/Ctrl/Alt.
            data.tracked = tracked;
            data.swallowed.clear();
        }
        // Another application may own a low-level hook ahead of ours, for
        // example when it already uses the shortcut being captured. Installing
        // a fresh hook puts Avro at the head of the chain so the gesture reaches
        // the capture state machine instead of disappearing into that app.
        let _ = request_refresh(true);
    }

    /// See [`super::end_capture`].
    pub(super) fn end_capture() {
        let tracked = async_modifiers();
        UI_STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.capture_preview = None;
            state.capture_commit = None;
        });
        let mut data = data().lock().unwrap();
        data.capture = None;
        data.capture_paused = false;
        data.tracked = tracked;
        data.capture_epoch = data.capture_epoch.wrapping_add(1);
    }

    /// See [`super::set_capture_paused`].
    pub(super) fn set_capture_paused(paused: bool) {
        data().lock().unwrap().capture_paused = paused;
    }

    /// See [`super::install`].
    pub(super) fn install<F>(on_action: F) -> bool
    where
        F: Fn(HotkeyAction) + 'static,
    {
        remove_raw_keyboard_input();
        if HOOK.load(Ordering::Relaxed) != 0 {
            UI_STATE.with(|state| {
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
            UI_STATE.with(|state| {
                state.borrow_mut().callback = Some(Rc::new(on_action));
            });
            let hook = install_hook_thread();
            if hook == 0 {
                return false;
            }
            arm_watchdog();
            true
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        static TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

        #[test]
        fn capture_start_and_end_resync_stale_modifiers() {
            let _guard = TESTS.lock().unwrap();
            let live = async_modifiers();
            let stale = live ^ MOD_SHIFT;
            data().lock().unwrap().tracked = stale;
            begin_capture(Rc::new(|_| {}), Rc::new(|_| {}));
            {
                let data = data().lock().unwrap();
                assert_eq!(data.tracked, live);
                assert_ne!(data.tracked, stale);
                assert!(data.capture.is_some());
            }

            let stale = live ^ MOD_CTRL;
            data().lock().unwrap().tracked = stale;
            end_capture();
            let data = data().lock().unwrap();
            assert_eq!(data.tracked, live);
            assert_ne!(data.tracked, stale);
            assert!(data.capture.is_none());
        }

        #[test]
        fn configured_ctrl_alt_toggles_are_swallowed_on_down_repeat_and_up() {
            let _guard = TESTS.lock().unwrap();
            let options = crate::settings_file::AvroSettingsState::default();
            {
                let mut data = data().lock().unwrap();
                data.bindings = crate::topbar_hotkeys::bindings_from_options(&options);
                data.suspended = false;
                data.capture = None;
                data.capture_paused = false;
                data.tracked = 0;
                data.swallowed.clear();
            }
            for (key, scan) in [(0x56_u32, 0x2F_u32), (0x42_u32, 0x30_u32)] {
                assert!(!handle_key(0x11, 0x1D, false, true, false));
                assert!(!handle_key(0x12, 0x38, false, true, false));
                assert!(handle_key(key, scan, false, true, false));
                assert!(handle_key(key, scan, false, true, false));
                assert!(handle_key(key, scan, false, false, true));
                assert!(!handle_key(0x12, 0x38, false, false, true));
                assert!(!handle_key(0x11, 0x1D, false, false, true));
            }
            {
                let mut queue = ui_queue().lock().unwrap();
                queue.pending.clear();
                queue.scheduled = false;
            }
            {
                let mut data = data().lock().unwrap();
                data.tracked = 0;
                data.swallowed.clear();
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::rc::Rc;

    use super::{Hotkey, HotkeyAction};

    pub(super) fn update_bindings(_bindings: Vec<(Hotkey, HotkeyAction)>) {}

    pub(super) fn set_suspended(_suspended: bool) {}

    pub(super) fn is_installed() -> bool {
        false
    }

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
                (0x42, MOD_CTRL | MOD_ALT, HotkeyAction::AnsiMode),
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
