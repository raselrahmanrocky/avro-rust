//! Per-window keyboard state when the Global output page selects
//! "Per Application Window".
//!
//! The full state ([`WindowKeyboardState`]) is kept in `avro-core`; this module
//! adds the Top Bar's current-window bookkeeping, foreground-window discovery
//! and the `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` watcher that makes focus
//! switches restore the target window's mode, output encoding, layout and ANSI
//! mapping immediately.

use avro_core::OutputMode;
use avro_core::dispatch::KeyboardMode;

pub use avro_core::window_state::{WindowKeyboardState, WindowStateManager};

/// The active layout's menu label in the default state.
const DEFAULT_LAYOUT: &str = crate::layouts::BUILTIN_PHONETIC_LABEL;

/// Reads the bar's current state and the selected ANSI encoding into one
/// per-window record.
#[must_use]
pub fn state_from_bar(
    state: &crate::topbar_state::TopBarState,
    ansi_encoding: &str,
) -> WindowKeyboardState {
    WindowKeyboardState {
        mode: if state.is_bangla {
            KeyboardMode::Bangla
        } else {
            KeyboardMode::SysDefault
        },
        output_mode: if state.output_unicode {
            OutputMode::Unicode
        } else {
            OutputMode::Ansi
        },
        layout_name: state.active_layout.clone(),
        ansi_encoding: ansi_encoding.to_owned(),
    }
}

/// Applies the mode, output selection and layout to a
/// [`TopBarState`](crate::topbar_state::TopBarState).
///
/// Returns whether the bar state changed. A layout label the current catalog
/// no longer offers is left alone so focus switching cannot leave the bar on a
/// stale menu row.
pub fn apply_state_to_bar(
    state: &WindowKeyboardState,
    bar: &mut crate::topbar_state::TopBarState,
) -> bool {
    let mut changed = false;
    let is_bangla = state.mode.is_bangla();
    if bar.is_bangla != is_bangla {
        bar.is_bangla = is_bangla;
        changed = true;
    }
    let output_unicode = state.output_mode != OutputMode::Ansi;
    if bar.output_unicode != output_unicode {
        bar.output_unicode = output_unicode;
        changed = true;
    }
    if !state.layout_name.is_empty()
        && bar.active_layout != state.layout_name
        && crate::layouts::find_by_label(&state.layout_name).is_some()
    {
        bar.active_layout.clone_from(&state.layout_name);
        changed = true;
    }
    changed
}

/// The remembered state of each window and the window currently in front.
#[derive(Debug)]
pub struct WindowModes {
    /// `0` global (one mode for all windows), `1` per application window.
    scope: i32,
    /// Full per-window table with the fallback state.
    manager: WindowStateManager,
    /// The window whose state the bar is showing now.
    current: isize,
}

impl Default for WindowModes {
    fn default() -> Self {
        Self {
            scope: 0,
            manager: WindowStateManager::new(WindowKeyboardState {
                layout_name: DEFAULT_LAYOUT.to_owned(),
                ..WindowKeyboardState::default()
            }),
            current: 0,
        }
    }
}

impl WindowModes {
    /// Sets the scope (`0` global, `1` per application window).
    ///
    /// Changing the scope drops the remembered states, as the original clears
    /// its window table when switching back to global.
    pub fn set_scope(&mut self, scope: i32) {
        let scope = i32::from(scope != 0);
        if scope != self.scope {
            self.scope = scope;
            self.manager.clear();
            self.current = 0;
        }
    }

    /// Whether the scope is per-window.
    #[must_use]
    pub fn is_per_window(&self) -> bool {
        self.scope != 0
    }

    /// The window the bar is currently following, or `0` before the first
    /// foreground application was observed.
    #[must_use]
    pub fn current_window(&self) -> isize {
        self.current
    }

    /// Records `current` for the window that was in front and answers the
    /// state `foreground` should show. `None` means the bar keeps its state.
    ///
    /// The first window inherits the shared state at startup. A newly seen
    /// window inherits the state the bar was showing; a window seen before
    /// restores its saved mode, output mode, layout and ANSI encoding.
    pub fn sync(
        &mut self,
        foreground: isize,
        current: WindowKeyboardState,
    ) -> Option<WindowKeyboardState> {
        if self.scope == 0 {
            return None;
        }
        if self.current == 0 {
            self.manager.set_default_state(current.clone());
            if foreground != 0 {
                self.current = foreground;
                self.manager.remember(foreground, current);
            }
            return None;
        }
        self.manager.remember(self.current, current.clone());
        if foreground == 0 || foreground == self.current {
            return None;
        }
        self.current = foreground;
        let wanted = if let Some(saved) = self.manager.state(foreground).cloned() {
            saved
        } else {
            let inherited = {
                self.manager.set_default_state(current);
                self.manager.default_state().clone()
            };
            self.manager.remember(foreground, inherited.clone());
            inherited
        };
        Some(wanted)
    }

    /// Updates the remembered state of the current foreground window after a
    /// manual change (mode key, Top Bar click, layout or ANSI encoding menu).
    pub fn remember_current(&mut self, state: WindowKeyboardState) {
        if self.scope == 0 {
            return;
        }
        if self.current == 0 {
            let foreground = last_app_window();
            if foreground == 0 {
                return;
            }
            self.current = foreground;
        }
        self.manager.remember(self.current, state);
    }

    /// Updates the remembered state for `foreground` after the input language
    /// was changed outside the Top Bar (Win+Space or the taskbar flyout), so
    /// leaving and returning to the window keeps the new mode.
    pub fn remember(&mut self, foreground: isize, state: WindowKeyboardState) {
        if self.scope == 0 || foreground == 0 {
            return;
        }
        if self.current == 0 {
            self.current = foreground;
        }
        if self.current == foreground {
            self.manager.remember(foreground, state);
        }
    }

    /// Removes entries for windows that no longer exist.
    ///
    /// Called periodically by the Top Bar timer; the current window is cleared
    /// too if it was destroyed so the next foreground observation starts a
    /// fresh entry.
    pub fn prune_destroyed(&mut self) {
        if self.scope == 0 {
            return;
        }
        let current_alive = self.current != 0 && is_window_alive(self.current);
        self.manager.prune(is_window_alive);
        if self.current != 0 && !current_alive {
            self.current = 0;
        }
    }
}

/// The foreground window of another application, or `0` when the foreground
/// window belongs to this process or to the shell's taskbar and popup menus.
#[must_use]
pub fn foreground_app_window() -> isize {
    imp::foreground_app_window()
}

/// The process id of the foreground window, or `None` when there is none.
#[must_use]
pub fn foreground_process_id() -> Option<u32> {
    imp::foreground_process_id()
}

/// Records the foreground app window, if another application is in front.
///
/// The Top Bar polls this so a mode toggle from a click on the bar itself can
/// still target the app that was in front before the click.
pub fn observe_foreground() {
    let _ = imp::foreground_app_window();
}

/// The last recorded foreground app window that still exists, or `0`.
#[must_use]
pub fn last_app_window() -> isize {
    imp::last_app_window()
}

/// Installs the out-of-context `EVENT_SYSTEM_FOREGROUND` WinEvent hook.
///
/// The handler receives the foreground application window handle, filtered so
/// this process's Top Bar, menus and Settings dialog never become a target.
/// The returned guard unhooks the event when dropped.
pub fn install_foreground_hook(handler: impl Fn(isize) + 'static) -> ForegroundHook {
    imp::install_foreground_hook(handler)
}

/// Keeps the foreground WinEvent hook alive; dropping it unhooks the event.
pub struct ForegroundHook {
    #[cfg(windows)]
    handle: isize,
}

impl Drop for ForegroundHook {
    fn drop(&mut self) {
        imp::uninstall_foreground_hook(self);
    }
}

fn is_window_alive(hwnd: isize) -> bool {
    imp::is_window_alive(hwnd)
}

#[cfg(windows)]
mod imp {
    use std::cell::{Cell, RefCell};
    use std::sync::atomic::{AtomicIsize, Ordering};

    use super::ForegroundHook;

    /// `EVENT_SYSTEM_FOREGROUND`.
    const EVENT_SYSTEM_FOREGROUND: u32 = 3;
    /// `WINEVENT_OUTOFCONTEXT`.
    const WINEVENT_OUTOFCONTEXT: u32 = 0;

    type WinEventCallback =
        Option<unsafe extern "system" fn(isize, u32, isize, i32, i32, u32, u32)>;
    type ForegroundHandler = Box<dyn Fn(isize)>;

    static LAST_APP_WINDOW: AtomicIsize = AtomicIsize::new(0);
    static FOREGROUND_HOOK: AtomicIsize = AtomicIsize::new(0);

    thread_local! {
        static FOREGROUND_HANDLER: RefCell<Option<ForegroundHandler>> =
            const { RefCell::new(None) };
        static FOREGROUND_HOOK_STATE: Cell<isize> = const { Cell::new(0) };
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetForegroundWindow() -> isize;
        fn GetWindowThreadProcessId(window: isize, pid: *mut u32) -> u32;
        fn GetClassNameW(window: isize, buffer: *mut u16, length: i32) -> i32;
        fn IsWindow(window: isize) -> i32;
        fn SetWinEventHook(
            event_min: u32,
            event_max: u32,
            module: isize,
            callback: WinEventCallback,
            process_id: u32,
            thread_id: u32,
            flags: u32,
        ) -> isize;
        fn UnhookWinEvent(hook: isize) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
    }

    /// Returns `window` when it is a real application window of another
    /// process, filtering out this process's Top Bar/dialogs and the shell's
    /// taskbar and popup-menu windows.
    fn app_window_from(window: isize) -> isize {
        if window == 0 {
            return 0;
        }
        let mut pid = 0_u32;
        // SAFETY: `window` is a live handle and `pid` is a live out-pointer.
        unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
        // SAFETY: `GetCurrentProcessId` is unconditional.
        if pid == unsafe { GetCurrentProcessId() } {
            return 0;
        }
        let mut buffer = [0_u16; 64];
        // SAFETY: the buffer is 64 wide and the length passed is its width.
        let length = unsafe { GetClassNameW(window, buffer.as_mut_ptr(), 64) };
        if let Ok(length) = usize::try_from(length) {
            let class = String::from_utf16_lossy(&buffer[..length]);
            if matches!(
                class.as_str(),
                "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "TrayNotifyWnd"
                    | "Progman"
                    | "WorkerW"
                    | "#32768"
                    | "ComboLBox"
                    | "PSDocDragFeedback"
            ) {
                return 0;
            }
        }
        LAST_APP_WINDOW.store(window, Ordering::Release);
        window
    }

    fn notify_foreground(window: isize) {
        let target = app_window_from(window);
        if target == 0 {
            return;
        }
        FOREGROUND_HANDLER.with(|slot| {
            if let Some(handler) = slot.borrow().as_ref() {
                handler(target);
            }
        });
    }

    /// The `SetWinEventHook` callback: forwards foreground changes to the
    /// registered handler on the installing (UI) thread.
    unsafe extern "system" fn win_event_proc(
        _hook: isize,
        event: u32,
        window: isize,
        _id_object: i32,
        _id_child: i32,
        _thread: u32,
        _time: u32,
    ) {
        if event != EVENT_SYSTEM_FOREGROUND {
            return;
        }
        // SAFETY: the WinEvent callback runs on the installing thread; the
        // foreground lookup and filtering are safe from here.
        let target = if window != 0 {
            window
        } else {
            unsafe { GetForegroundWindow() }
        };
        notify_foreground(target);
    }

    pub(super) fn foreground_app_window() -> isize {
        // SAFETY: `GetForegroundWindow` has no preconditions.
        let window = unsafe { GetForegroundWindow() };
        app_window_from(window)
    }

    pub(super) fn foreground_process_id() -> Option<u32> {
        // SAFETY: `GetForegroundWindow` has no preconditions.
        let window = unsafe { GetForegroundWindow() };
        if window == 0 {
            return None;
        }
        let mut pid = 0_u32;
        // SAFETY: `window` is a live handle and `pid` is a live out-pointer.
        unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
        (pid != 0).then_some(pid)
    }

    pub(super) fn last_app_window() -> isize {
        let window = LAST_APP_WINDOW.load(Ordering::Acquire);
        // SAFETY: `IsWindow` accepts any handle and only reads it.
        if window != 0 && unsafe { IsWindow(window) } != 0 {
            window
        } else {
            0
        }
    }

    pub(super) fn is_window_alive(hwnd: isize) -> bool {
        // SAFETY: `IsWindow` accepts any handle value.
        hwnd != 0 && unsafe { IsWindow(hwnd) } != 0
    }

    pub(super) fn install_foreground_hook(handler: impl Fn(isize) + 'static) -> ForegroundHook {
        FOREGROUND_HANDLER.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(handler));
        });
        // SAFETY: the callback lives for the process, and the module is null
        // for an out-of-context hook that covers all processes and threads.
        let handle = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                0,
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if handle != 0 {
            FOREGROUND_HOOK.store(handle, Ordering::Release);
            FOREGROUND_HOOK_STATE.with(|cell| cell.set(handle));
        }
        ForegroundHook { handle }
    }

    pub(super) fn uninstall_foreground_hook(hook: &mut ForegroundHook) {
        if hook.handle != 0 {
            // SAFETY: `hook.handle` came from a successful SetWinEventHook.
            unsafe {
                let _ = UnhookWinEvent(hook.handle);
            }
            if FOREGROUND_HOOK.load(Ordering::Acquire) == hook.handle {
                FOREGROUND_HOOK.store(0, Ordering::Release);
            }
            FOREGROUND_HOOK_STATE.with(|cell| {
                if cell.get() == hook.handle {
                    cell.set(0);
                }
            });
            hook.handle = 0;
        }
        FOREGROUND_HANDLER.with(|slot| {
            *slot.borrow_mut() = None;
        });
    }
}

#[cfg(not(windows))]
mod imp {
    use super::ForegroundHook;

    pub(super) fn foreground_app_window() -> isize {
        0
    }

    pub(super) fn foreground_process_id() -> Option<u32> {
        None
    }

    pub(super) fn last_app_window() -> isize {
        0
    }

    pub(super) fn is_window_alive(_hwnd: isize) -> bool {
        true
    }

    pub(super) fn install_foreground_hook(_handler: impl Fn(isize) + 'static) -> ForegroundHook {
        ForegroundHook {}
    }

    pub(super) fn uninstall_foreground_hook(_hook: &mut ForegroundHook) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topbar_state::TopBarState;
    use avro_core::Session;
    use avro_core::layout::{Layout, LayoutId};

    fn phonetic_session() -> Session {
        Session::new(Layout::new(
            LayoutId::from(avro_core::dispatch::PHONETIC_LAYOUT_ID),
            "Avro Phonetic",
        ))
        .expect("the phonetic layout always opens")
    }

    fn state(is_bangla: bool, unicode: bool) -> WindowKeyboardState {
        WindowKeyboardState {
            mode: if is_bangla {
                KeyboardMode::Bangla
            } else {
                KeyboardMode::SysDefault
            },
            output_mode: if unicode {
                OutputMode::Unicode
            } else {
                OutputMode::Ansi
            },
            layout_name: String::from(DEFAULT_LAYOUT),
            ansi_encoding: String::from("Default"),
        }
    }

    fn apply_to_session(state: &WindowKeyboardState, session: &mut Session) -> TopBarState {
        let mut bar = TopBarState::new();
        apply_state_to_bar(state, &mut bar);
        bar.apply_all(session).expect("the phonetic layout opens");
        bar
    }

    #[test]
    fn global_scope_never_changes_the_state() {
        let mut modes = WindowModes::default();
        assert!(!modes.is_per_window());
        let bangla = state(true, false);
        assert_eq!(modes.sync(10, bangla.clone()), None);
        assert_eq!(modes.sync(20, bangla), None);
    }

    #[test]
    fn per_window_scope_remembers_each_window() {
        let mut modes = WindowModes::default();
        modes.set_scope(1);
        assert!(modes.is_per_window());
        let bangla = state(true, true);
        // The first foreground window keeps the state the bar already shows.
        assert_eq!(modes.sync(10, bangla.clone()), None);
        assert_eq!(modes.sync(10, bangla.clone()), None);
        // A new window inherits the state the bar was showing.
        assert_eq!(modes.sync(20, bangla.clone()), Some(bangla.clone()));
        // Changing 20 to English keeps 10 Bangla.
        let english = state(false, true);
        assert_eq!(modes.sync(20, english.clone()), None);
        assert_eq!(modes.sync(10, english.clone()), Some(bangla.clone()));
        assert_eq!(modes.sync(20, bangla), Some(english));
    }

    #[test]
    fn switching_windows_restores_engine_mode_and_label() {
        let mut modes = WindowModes::default();
        modes.set_scope(1);
        let window_one = 1_isize;
        let window_two = 2_isize;
        let bangla_ansi = state(true, false);
        let bangla_unicode = state(true, true);

        // Seed HWND(1) = (Bangla, ANSI).
        assert_eq!(modes.sync(window_one, bangla_ansi.clone()), None);
        // Focus HWND(2); it initially inherits HWND(1)'s state.
        assert_eq!(
            modes.sync(window_two, bangla_ansi.clone()),
            Some(bangla_ansi.clone())
        );
        // Change HWND(2) to (Bangla, Unicode).
        assert_eq!(modes.sync(window_two, bangla_unicode.clone()), None);

        // Switch back to HWND(1): restores (Bangla, Ansi), label "ANSI".
        let restored_one = modes
            .sync(window_one, bangla_unicode.clone())
            .expect("HWND(1) was remembered");
        assert_eq!(restored_one, bangla_ansi);
        let mut session = phonetic_session();
        let bar = apply_to_session(&restored_one, &mut session);
        assert_eq!(session.keyboard_mode(), KeyboardMode::Bangla);
        assert_eq!(session.mode(), OutputMode::Ansi);
        assert_eq!(bar.mode_button_label(), "ANSI");

        // Switch to HWND(2): restores (Bangla, Unicode), label "বাংলা".
        let restored_two = modes
            .sync(window_two, restored_one)
            .expect("HWND(2) was remembered");
        assert_eq!(restored_two, bangla_unicode);
        let bar = apply_to_session(&restored_two, &mut session);
        assert_eq!(session.keyboard_mode(), KeyboardMode::Bangla);
        assert_eq!(session.mode(), OutputMode::Unicode);
        assert_eq!(bar.mode_button_label(), "বাংলা");
    }

    #[test]
    fn per_window_state_restores_layout_and_ansi_encoding() {
        let mut modes = WindowModes::default();
        modes.set_scope(1);
        let one = WindowKeyboardState {
            layout_name: String::from("Bijoy Layout"),
            ansi_encoding: String::from("V2 (Bijoy Modern)"),
            ..state(true, false)
        };
        let two = WindowKeyboardState {
            layout_name: String::from("Avro Phonetic (English to Bangla)"),
            ansi_encoding: String::from("Default"),
            ..state(true, true)
        };
        assert_eq!(modes.sync(1, one.clone()), None);
        assert_eq!(modes.sync(2, one.clone()), Some(one.clone()));
        assert_eq!(modes.sync(2, two.clone()), None);
        assert_eq!(modes.sync(1, two.clone()), Some(one.clone()));
        assert_eq!(modes.sync(2, one), Some(two));
    }

    #[test]
    fn startup_keeps_the_shared_state_for_the_first_window() {
        let mut modes = WindowModes::default();
        modes.set_scope(1);
        let shared = state(true, true);
        assert_eq!(modes.sync(10, shared.clone()), None);
        assert_eq!(modes.sync(10, shared), None);
    }

    #[test]
    fn switching_back_to_global_drops_the_table() {
        let mut modes = WindowModes::default();
        modes.set_scope(1);
        let english = state(false, true);
        let bangla = state(true, true);
        assert_eq!(modes.sync(10, english.clone()), None);
        modes.sync(10, bangla.clone());
        modes.set_scope(0);
        modes.set_scope(1);
        assert_eq!(modes.sync(10, english.clone()), None);
        assert_eq!(modes.sync(20, bangla.clone()), Some(bangla));
    }

    #[test]
    fn an_external_language_change_updates_the_current_window() {
        let mut modes = WindowModes::default();
        modes.set_scope(1);
        let bangla = state(true, true);
        let english = state(false, true);
        assert_eq!(modes.sync(10, bangla.clone()), None);
        modes.remember(10, english.clone());
        // A second window inherits the state the bar now shows.
        assert_eq!(modes.sync(20, english.clone()), Some(english.clone()));
        modes.remember(20, bangla.clone());
        assert_eq!(modes.sync(10, bangla.clone()), Some(english.clone()));
        assert_eq!(modes.sync(20, english), Some(bangla));
    }

    #[test]
    fn global_scope_ignores_external_language_changes() {
        let mut modes = WindowModes::default();
        modes.remember(10, state(true, true));
        assert_eq!(modes.sync(20, state(false, true)), None);
    }

    #[test]
    fn manual_changes_remember_the_current_window() {
        let mut modes = WindowModes::default();
        modes.set_scope(1);
        let bangla = state(true, true);
        let ansi = state(true, false);
        assert_eq!(modes.sync(10, bangla.clone()), None);
        modes.remember_current(ansi.clone());
        assert_eq!(modes.sync(20, ansi.clone()), Some(ansi.clone()));
        modes.remember_current(bangla.clone());
        assert_eq!(modes.sync(10, bangla.clone()), Some(ansi.clone()));
        assert_eq!(modes.sync(20, ansi), Some(bangla));
    }

    #[test]
    fn destroyed_windows_are_pruned_from_the_table() {
        let mut manager = WindowStateManager::default();
        manager.remember(1, state(true, false));
        manager.remember(2, state(true, true));
        assert_eq!(manager.prune(|hwnd| hwnd == 1), 1);
        assert!(manager.state(1).is_some());
        assert!(manager.state(2).is_none());
    }
}
