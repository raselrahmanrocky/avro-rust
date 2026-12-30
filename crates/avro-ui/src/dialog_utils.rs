//! Centralized Win32 message boxes and topmost dialog handling.
//!
//! Every alert, confirmation and warning in this crate goes through
//! [`show_topmost_message_box`] so the prompt is always topmost, foreground and
//! modal instead of disappearing behind the application the user is typing in.
//! File pickers and custom windows share [`pin_dialog_topmost`] and
//! [`dialog_owner`] for the same reason.

/// The `MB_OK` button set.
pub const MB_OK: u32 = 0x0000_0000;
/// The `MB_YESNOCANCEL` button set.
pub const MB_YESNOCANCEL: u32 = 0x0000_0003;
/// The `MB_YESNO` button set.
pub const MB_YESNO: u32 = 0x0000_0004;
/// The `MB_ICONWARNING` icon.
pub const MB_ICONWARNING: u32 = 0x0000_0030;
/// The `MB_ICONINFORMATION` icon.
pub const MB_ICONINFORMATION: u32 = 0x0000_0040;
/// Put the second button (usually No/Cancel) as the default.
pub const MB_DEFBUTTON2: u32 = 0x0000_0100;
/// Put the third button as the default.
pub const MB_DEFBUTTON3: u32 = 0x0000_0200;
/// The `IDYES` message-box result.
pub const IDYES: i32 = 6;

/// `MB_TASKMODAL`: disables the calling thread's other top-level windows.
const MB_TASKMODAL: u32 = 0x0000_2000;
/// `MB_SETFOREGROUND`: brings the message box to the foreground immediately.
const MB_SETFOREGROUND: u32 = 0x0001_0000;
/// `MB_TOPMOST`: stays above all non-topmost desktop windows.
const MB_TOPMOST: u32 = 0x0004_0000;

/// Composes the mandatory topmost, foreground and modal flags with `extra_flags`.
fn topmost_message_flags(extra_flags: u32) -> u32 {
    extra_flags | MB_TOPMOST | MB_SETFOREGROUND | MB_TASKMODAL
}

/// Returns the window that should own a dialog opened by this thread.
///
/// Prefers the thread's active window, then this process's Top Bar window,
/// then a foreground window owned by this process. Returns zero only when this
/// process has no suitable window to own the dialog.
#[must_use]
pub fn dialog_owner() -> isize {
    imp::dialog_owner()
}

/// Shows a message box that is always topmost, foreground and task-modal.
///
/// `extra_flags` carries the button and icon choices (for example [`MB_OK`] and
/// [`MB_ICONINFORMATION`]); the mandatory `MB_TOPMOST`, `MB_SETFOREGROUND` and
/// `MB_TASKMODAL` flags are added here and cannot be omitted by callers. A zero
/// `parent` falls back to [`dialog_owner`].
pub fn show_topmost_message_box(
    parent: isize,
    title: &str,
    message: &str,
    extra_flags: u32,
) -> i32 {
    imp::show_topmost_message_box(parent, title, message, topmost_message_flags(extra_flags))
}

/// Pins a live dialog window to the topmost band and gives it foreground focus.
///
/// Used by the file-picker hook and any custom dialog that is not presented
/// through the central window presentation pipeline.
pub fn pin_dialog_topmost(hwnd: isize) {
    imp::pin_dialog_topmost(hwnd);
}

#[cfg(windows)]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    /// `GWL_EXSTYLE`: the extended style word.
    const GWL_EXSTYLE: i32 = -20;
    /// `WS_EX_TOPMOST`: always above non-topmost windows.
    const WS_EX_TOPMOST: i32 = 0x0000_0008;
    /// `HWND_TOPMOST`: the topmost z-order band.
    const HWND_TOPMOST: isize = -1;
    /// `SWP_NOSIZE` / `SWP_NOMOVE` / `SWP_FRAMECHANGED` / `SWP_SHOWWINDOW`.
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    /// `SW_SHOW`.
    const SW_SHOW: i32 = 5;
    /// The dialog class of `MessageBoxW`.
    const DIALOG_CLASS: &str = "#32770";
    /// The Top Bar's native window title.
    const TOP_BAR_TITLE: &str = "Avro Top Bar";

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(window: isize, text: *const u16, caption: *const u16, kind: u32) -> i32;
        fn GetActiveWindow() -> isize;
        fn GetForegroundWindow() -> isize;
        fn GetWindowThreadProcessId(window: isize, process_id: *mut u32) -> u32;
        fn EnumWindows(
            callback: Option<unsafe extern "system" fn(isize, isize) -> i32>,
            parameter: isize,
        ) -> i32;
        fn GetWindowTextW(window: isize, buffer: *mut u16, count: i32) -> i32;
        fn GetWindowLongW(window: isize, index: i32) -> i32;
        fn SetWindowLongW(window: isize, index: i32, value: i32) -> i32;
        fn SetWindowPos(
            window: isize,
            insert_after: isize,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            flags: u32,
        ) -> i32;
        fn BringWindowToTop(window: isize) -> i32;
        fn SetForegroundWindow(window: isize) -> i32;
        fn SetFocus(window: isize) -> isize;
        fn ShowWindow(window: isize, command: i32) -> i32;
        fn GetClassNameW(window: isize, buffer: *mut u16, count: i32) -> i32;
        fn IsWindowVisible(window: isize) -> i32;
        fn EnumThreadWindows(
            thread_id: u32,
            callback: Option<unsafe extern "system" fn(isize, isize) -> i32>,
            parameter: isize,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
        fn GetCurrentThreadId() -> u32;
    }

    struct Search<'a> {
        pid: u32,
        title: &'a str,
        found: isize,
    }

    unsafe extern "system" fn visit(window: isize, parameter: isize) -> i32 {
        // SAFETY: `EnumWindows` passes the live `Search` the caller supplied.
        let search = unsafe { &mut *(parameter as *mut Search<'_>) };
        let mut pid = 0_u32;
        // SAFETY: the handle comes from the current enumeration.
        unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
        if pid != search.pid {
            return 1;
        }
        let mut buffer = [0_u16; 256];
        // SAFETY: the buffer is live for the call and its length is its width.
        let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), 256) };
        let Ok(length) = usize::try_from(length) else {
            return 1;
        };
        if length == 0 {
            return 1;
        }
        if String::from_utf16_lossy(&buffer[..length]) == search.title {
            search.found = window;
            return 0;
        }
        1
    }

    fn find_top_bar(pid: u32) -> isize {
        let mut search = Search {
            pid,
            title: TOP_BAR_TITLE,
            found: 0,
        };
        // SAFETY: the callback and the `Search` it receives live for the call.
        unsafe { EnumWindows(Some(visit), (&raw mut search) as isize) };
        search.found
    }

    fn same_process(hwnd: isize, pid: u32) -> bool {
        let mut window_pid = 0_u32;
        // SAFETY: `hwnd` is a live handle and `window_pid` is a valid out-pointer.
        unsafe { GetWindowThreadProcessId(hwnd, &raw mut window_pid) };
        window_pid == pid
    }

    pub(super) fn dialog_owner() -> isize {
        // SAFETY: both probes take no arguments and return plain handles.
        let active = unsafe { GetActiveWindow() };
        if active != 0 {
            return active;
        }
        // SAFETY: `GetCurrentProcessId` has no preconditions.
        let pid = unsafe { GetCurrentProcessId() };
        let top_bar = find_top_bar(pid);
        if top_bar != 0 {
            return top_bar;
        }
        // SAFETY: `GetForegroundWindow` has no preconditions.
        let foreground = unsafe { GetForegroundWindow() };
        if foreground != 0 && same_process(foreground, pid) {
            return foreground;
        }
        0
    }

    fn wide(text: &str) -> Vec<u16> {
        OsStr::new(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    struct Dialogs {
        windows: Vec<isize>,
    }

    fn is_dialog_class(window: isize) -> bool {
        let mut buffer = [0_u16; 16];
        // SAFETY: the window is live and the buffer is valid for the call.
        let length = unsafe { GetClassNameW(window, buffer.as_mut_ptr(), 16) };
        let Ok(length) = usize::try_from(length) else {
            return false;
        };
        let class = &buffer[..length.min(16)];
        let expected: Vec<u16> = DIALOG_CLASS.encode_utf16().collect();
        class == expected.as_slice()
    }

    unsafe extern "system" fn collect_dialogs(window: isize, parameter: isize) -> i32 {
        // SAFETY: `EnumThreadWindows` passes the live `Dialogs` supplied below.
        let dialogs = unsafe { &mut *(parameter as *mut Dialogs) };
        if is_dialog_class(window) {
            dialogs.windows.push(window);
        }
        1
    }

    fn thread_dialogs(thread_id: u32) -> Vec<isize> {
        let mut dialogs = Dialogs {
            windows: Vec::new(),
        };
        // SAFETY: the callback and the `Dialogs` it receives live for the call.
        unsafe {
            EnumThreadWindows(
                thread_id,
                Some(collect_dialogs),
                (&raw mut dialogs) as isize,
            );
        }
        dialogs.windows
    }

    /// Shows a newly created message-box dialog if its modal loop left it
    /// hidden, then pins it topmost and foreground.
    ///
    /// Windows can create a `MessageBoxW` dialog hidden when the prompt is
    /// opened directly from a native popup-menu command. The dialog's modal
    /// loop blocks the calling thread, so a short helper thread watches the
    /// thread's dialog windows and forces the new one visible.
    fn reveal_new_dialog(thread_id: u32, baseline: Vec<isize>, stop: Arc<AtomicBool>) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
            if let Some(window) = thread_dialogs(thread_id)
                .into_iter()
                .find(|window| !baseline.contains(window))
            {
                std::thread::sleep(Duration::from_millis(15));
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                // SAFETY: the handle was visible in the thread's window list a
                // moment ago and is still owned by the blocked UI thread.
                if unsafe { IsWindowVisible(window) } == 0 {
                    unsafe { ShowWindow(window, SW_SHOW) };
                }
                pin_dialog_topmost(window);
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub(super) fn show_topmost_message_box(
        parent: isize,
        title: &str,
        message: &str,
        flags: u32,
    ) -> i32 {
        let parent = if parent == 0 { dialog_owner() } else { parent };
        let text = wide(message);
        let caption = wide(title);
        // SAFETY: `GetCurrentThreadId` has no preconditions.
        let thread_id = unsafe { GetCurrentThreadId() };
        let baseline = thread_dialogs(thread_id);
        let stop = Arc::new(AtomicBool::new(false));
        let watcher = {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || reveal_new_dialog(thread_id, baseline, stop))
        };
        // SAFETY: both strings are live and NUL-terminated for the call.
        let result = unsafe { MessageBoxW(parent, text.as_ptr(), caption.as_ptr(), flags) };
        stop.store(true, Ordering::Relaxed);
        let _ = watcher.join();
        result
    }

    pub(super) fn pin_dialog_topmost(hwnd: isize) {
        if hwnd == 0 {
            return;
        }
        // SAFETY: `hwnd` is a live dialog handle for the duration of the call.
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
            let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, style | WS_EX_TOPMOST);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(hwnd);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub(super) fn dialog_owner() -> isize {
        0
    }

    pub(super) fn show_topmost_message_box(
        _parent: isize,
        title: &str,
        message: &str,
        _flags: u32,
    ) -> i32 {
        eprintln!("{title}: {message}");
        0
    }

    pub(super) fn pin_dialog_topmost(_hwnd: isize) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_box_gets_topmost_foreground_and_task_modal_flags() {
        let flags = topmost_message_flags(MB_OK | MB_ICONINFORMATION);
        assert_ne!(flags & MB_TOPMOST, 0);
        assert_ne!(flags & MB_SETFOREGROUND, 0);
        assert_ne!(flags & MB_TASKMODAL, 0);
        assert_ne!(flags & MB_ICONINFORMATION, 0);

        let warning = topmost_message_flags(MB_YESNO | MB_ICONWARNING);
        assert_ne!(warning & MB_TOPMOST, 0);
        assert_ne!(warning & MB_SETFOREGROUND, 0);
        assert_ne!(warning & MB_TASKMODAL, 0);
        assert_ne!(warning & MB_YESNO, MB_OK);
        assert_ne!(warning & MB_ICONWARNING, 0);
    }
}
