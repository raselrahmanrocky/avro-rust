//! Per-window keyboard mode when the Global output page selects
//! "Per Application Window".

use std::collections::HashMap;

/// The remembered mode of each window and the window currently in front.
#[derive(Debug, Default)]
pub struct WindowModes {
    /// `0` global (one mode for all windows), `1` per application window.
    scope: i32,
    /// The last mode each foreground window had.
    modes: HashMap<isize, bool>,
    /// The window whose mode the bar is showing now.
    current: isize,
}

impl WindowModes {
    /// Sets the scope (`0` global, `1` per application window).
    ///
    /// Changing the scope drops the remembered modes, as the original clears
    /// its window table when switching back to global.
    pub fn set_scope(&mut self, scope: i32) {
        let scope = i32::from(scope != 0);
        if scope != self.scope {
            self.scope = scope;
            self.modes.clear();
            self.current = 0;
        }
    }

    /// Whether the scope is per-window.
    #[must_use]
    pub fn is_per_window(&self) -> bool {
        self.scope != 0
    }

    /// Records `current_mode` for the window that was in front and answers the
    /// mode `foreground` should show. `None` means the bar keeps its mode.
    pub fn sync(&mut self, foreground: isize, current_mode: bool) -> Option<bool> {
        if self.scope == 0 {
            return None;
        }
        if self.current == 0 {
            if foreground != 0 {
                self.current = foreground;
                self.modes.insert(foreground, current_mode);
            }
            return None;
        }
        self.modes.insert(self.current, current_mode);
        if foreground == 0 || foreground == self.current {
            return None;
        }
        self.current = foreground;
        Some(self.modes.get(&foreground).copied().unwrap_or(current_mode))
    }

    /// Updates the remembered mode for the foreground window after the input
    /// language was changed outside the Top Bar (Win+Space or the taskbar
    /// flyout), so leaving and returning to the window keeps the new mode.
    pub fn remember(&mut self, foreground: isize, mode: bool) {
        if self.scope == 0 || foreground == 0 {
            return;
        }
        if self.current == 0 {
            self.current = foreground;
        }
        if self.current == foreground {
            self.modes.insert(foreground, mode);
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

#[cfg(windows)]
mod imp {
    use std::sync::atomic::{AtomicIsize, Ordering};

    static LAST_APP_WINDOW: AtomicIsize = AtomicIsize::new(0);

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetForegroundWindow() -> isize;
        fn GetWindowThreadProcessId(window: isize, pid: *mut u32) -> u32;
        fn GetClassNameW(window: isize, buffer: *mut u16, length: i32) -> i32;
        fn IsWindow(window: isize) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
    }

    pub(super) fn foreground_app_window() -> isize {
        // SAFETY: `GetForegroundWindow` has no preconditions.
        let window = unsafe { GetForegroundWindow() };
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
}

#[cfg(not(windows))]
mod imp {
    pub(super) fn foreground_app_window() -> isize {
        0
    }

    pub(super) fn foreground_process_id() -> Option<u32> {
        None
    }

    pub(super) fn last_app_window() -> isize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_scope_never_changes_the_mode() {
        let mut modes = WindowModes::default();
        assert!(!modes.is_per_window());
        assert_eq!(modes.sync(10, true), None);
        assert_eq!(modes.sync(20, false), None);
    }

    #[test]
    fn per_window_scope_remembers_each_window() {
        let mut modes = WindowModes::default();
        modes.set_scope(1);
        assert!(modes.is_per_window());
        // The first foreground window keeps the mode the bar already shows.
        assert_eq!(modes.sync(10, true), None);
        assert_eq!(modes.sync(10, true), None);
        // A new window inherits the mode the bar was showing.
        assert_eq!(modes.sync(20, true), Some(true));
        // Toggling in 20 gives it its own English mode, while 10 stays Bangla.
        assert_eq!(modes.sync(20, false), None);
        assert_eq!(modes.sync(10, false), Some(true));
        assert_eq!(modes.sync(20, true), Some(false));
    }

    #[test]
    fn startup_keeps_the_shared_mode_for_the_first_window() {
        let mut modes = WindowModes::default();
        modes.set_scope(1);
        assert_eq!(modes.sync(10, true), None);
        assert_eq!(modes.sync(10, true), None);
    }

    #[test]
    fn switching_back_to_global_drops_the_table() {
        let mut modes = WindowModes::default();
        modes.set_scope(1);
        assert_eq!(modes.sync(10, false), None);
        modes.sync(10, true);
        modes.set_scope(0);
        modes.set_scope(1);
        assert_eq!(modes.sync(10, false), None);
        assert_eq!(modes.sync(20, true), Some(true));
    }

    #[test]
    fn an_external_language_change_updates_the_current_window() {
        let mut modes = WindowModes::default();
        modes.set_scope(1);
        assert_eq!(modes.sync(10, true), None);
        modes.remember(10, false);
        // A second window inherits the mode the bar now shows.
        assert_eq!(modes.sync(20, false), Some(false));
        modes.remember(20, true);
        assert_eq!(modes.sync(10, true), Some(false));
        assert_eq!(modes.sync(20, false), Some(true));
    }

    #[test]
    fn global_scope_ignores_external_language_changes() {
        let mut modes = WindowModes::default();
        modes.remember(10, true);
        assert_eq!(modes.sync(20, false), None);
    }
}
