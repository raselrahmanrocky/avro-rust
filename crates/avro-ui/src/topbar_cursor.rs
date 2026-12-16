//! The emblem's drag cursor.
//!
//! The original `TTopBar` gives `ImgAppIcon` (`uTopBar.dfm`) the Delphi
//! `crMultiDrag` cursor — the arrow with the stacked pages that tells the user
//! the emblem drags the bar. Every other control keeps the desktop's default
//! arrow, and the bar's empty background has no move cursor at all: dragging is
//! only possible from the emblem.
//!
//! Slint's `mouse-cursor` is a small CSS-like set and cannot name `crMultiDrag`,
//! so on Windows this module subclasses the bar window's procedure and answers
//! `WM_SETCURSOR` itself while the pointer is inside the emblem's hit rectangle
//! (`0..36` x `0..30`, the original's 36 px gutter). The cursor bitmap is the
//! original's 32x32 `crMultiDrag` resource, kept in `ui/cursors/multi-drag.cursor`
//! (`RT_CURSOR` data: hotspot + DIB) and created once with
//! `CreateIconFromResourceEx`.
//!
//! Off Windows there is nothing to subclass and [`install`] answers `false`.

/// Installs the emblem cursor on this process's bar window.
///
/// Returns `true` when the window was found and subclassed. The controller
/// retries for a short while after the bar is created, because the native
/// window does not exist until the backend maps it.
#[must_use]
pub fn install() -> bool {
    imp::install()
}

#[cfg(windows)]
mod imp {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicIsize, Ordering};

    use crate::topbar_transparency::WINDOW_TITLE;

    /// The emblem's hit rectangle in logical pixels (`topbar.slint`'s
    /// `avro-icon` control: `hit-x: 0`, `hit-y: 0`, `hit-width: 36`,
    /// `hit-height: 30`).
    const EMBLEM_WIDTH: i32 = 36;
    const EMBLEM_HEIGHT: i32 = 30;

    /// `WM_SETCURSOR`.
    const WM_SETCURSOR: u32 = 0x0020;
    /// `HTCLIENT`: the cursor is over the client area.
    const HTCLIENT: usize = 1;
    /// `GWL_WNDPROC` / `GWLP_WNDPROC`.
    const GWLP_WNDPROC: i32 = -4;
    /// `CreateIconFromResourceEx` version for cursors/icons.
    const ICON_VERSION: u32 = 0x0003_0000;

    /// The classic multi-drag cursor's raw `RT_CURSOR` resource data.
    static CURSOR_DATA: &[u8] = include_bytes!("../ui/cursors/multi-drag.cursor");

    /// The bar's original window procedure, called for every other message.
    static OLD_PROC: AtomicIsize = AtomicIsize::new(0);

    /// The created cursor, so it lives as long as the process.
    static CURSOR: OnceLock<isize> = OnceLock::new();

    type WndProc = unsafe extern "system" fn(isize, u32, usize, isize) -> isize;

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    /// What `EnumWindows` collects: the process and title it looks for.
    struct Search<'a> {
        pid: u32,
        title: &'a str,
        found: isize,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumWindows(
            callback: Option<unsafe extern "system" fn(isize, isize) -> i32>,
            parameter: isize,
        ) -> i32;
        fn GetWindowThreadProcessId(window: isize, pid: *mut u32) -> u32;
        fn IsWindowVisible(window: isize) -> i32;
        fn GetWindowTextW(window: isize, buffer: *mut u16, length: i32) -> i32;
        fn SetCursor(cursor: isize) -> isize;
        fn GetCursorPos(point: *mut Point) -> i32;
        fn ScreenToClient(window: isize, point: *mut Point) -> i32;
        fn GetDpiForWindow(window: isize) -> u32;
        fn CreateIconFromResourceEx(
            data: *const u8,
            size: u32,
            icon: i32,
            version: u32,
            width: i32,
            height: i32,
            flags: u32,
        ) -> isize;
        fn DefWindowProcW(window: isize, message: u32, wparam: usize, lparam: isize) -> isize;
    }

    #[cfg(target_pointer_width = "64")]
    #[link(name = "user32")]
    unsafe extern "system" {
        #[link_name = "SetWindowLongPtrW"]
        fn set_window_long_ptr(window: isize, index: i32, value: isize) -> isize;
    }

    #[cfg(target_pointer_width = "32")]
    #[link(name = "user32")]
    unsafe extern "system" {
        #[link_name = "SetWindowLongW"]
        fn set_window_long_ptr(window: isize, index: i32, value: isize) -> isize;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
        fn MulDiv(number: i32, numerator: i32, denominator: i32) -> i32;
    }

    /// The callback `EnumWindows` drives: keep the first visible window of this
    /// process whose title is the bar's.
    ///
    /// # Safety
    ///
    /// `parameter` must be the live `&mut Search` the caller passed.
    unsafe extern "system" fn visit(window: isize, parameter: isize) -> i32 {
        // SAFETY: the caller passes a live `&mut Search` for this call only.
        let search = unsafe { &mut *(parameter as *mut Search<'_>) };
        let mut pid = 0_u32;
        // SAFETY: `window` is a live handle and `pid` is a live out-pointer.
        unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
        if pid != search.pid {
            return 1;
        }
        // SAFETY: `EnumWindows` supplied a valid handle.
        if unsafe { IsWindowVisible(window) } == 0 {
            return 1;
        }
        let mut buffer = [0_u16; 128];
        // SAFETY: the buffer is 128 wide and the length is its width.
        let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), 128) };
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

    /// Finds this process's bar window by its title.
    fn find(title: &str) -> Option<isize> {
        // SAFETY: `GetCurrentProcessId` is unconditional.
        let pid = unsafe { GetCurrentProcessId() };
        let mut search = Search {
            pid,
            title,
            found: 0,
        };
        // SAFETY: the callback and the search it gets both live for the call.
        unsafe { EnumWindows(Some(visit), (&raw mut search) as isize) };
        (search.found != 0).then_some(search.found)
    }

    /// The multi-drag cursor, created once from its resource data.
    fn cursor() -> isize {
        *CURSOR.get_or_init(|| {
            // SAFETY: the data is the static cursor resource, `icon = 0` asks
            // for a cursor, and the version is the documented 3.0 value.
            unsafe {
                CreateIconFromResourceEx(
                    CURSOR_DATA.as_ptr(),
                    u32::try_from(CURSOR_DATA.len()).unwrap_or(0),
                    0,
                    ICON_VERSION,
                    0,
                    0,
                    0,
                )
            }
        })
    }

    /// The bar's subclassed window procedure.
    unsafe extern "system" fn bar_proc(
        window: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        if message == WM_SETCURSOR && (lparam as usize & 0xFFFF) == HTCLIENT {
            let mut point = Point { x: 0, y: 0 };
            // SAFETY: the point is a live out-pointer and the window is live.
            let inside = unsafe {
                GetCursorPos(&raw mut point) != 0 && ScreenToClient(window, &raw mut point) != 0
            };
            if inside {
                // SAFETY: `GetDpiForWindow` has no preconditions.
                let dpi = unsafe { GetDpiForWindow(window) };
                let dpi = if dpi == 0 {
                    96
                } else {
                    i32::try_from(dpi).unwrap_or(96)
                };
                // SAFETY: plain integer arithmetic.
                let width = unsafe { MulDiv(EMBLEM_WIDTH, dpi, 96) };
                let height = unsafe { MulDiv(EMBLEM_HEIGHT, dpi, 96) };
                if point.x >= 0 && point.y >= 0 && point.x < width && point.y < height {
                    let cursor = cursor();
                    if cursor != 0 {
                        // SAFETY: the cursor was created for this process.
                        unsafe { SetCursor(cursor) };
                        return 1;
                    }
                }
            }
        }
        let old = OLD_PROC.load(Ordering::Relaxed);
        if old != 0 {
            // SAFETY: `old` is the window procedure installed before this one.
            let old: WndProc = unsafe { std::mem::transmute(old) };
            // SAFETY: forwarding this message to the previous procedure.
            return unsafe { old(window, message, wparam, lparam) };
        }
        // SAFETY: default processing for an unhandled message.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    /// See [`super::install`].
    pub(super) fn install() -> bool {
        if cursor() == 0 {
            return false;
        }
        let Some(window) = find(WINDOW_TITLE) else {
            return false;
        };
        let proc = bar_proc as *const () as isize;
        let old = OLD_PROC.load(Ordering::Relaxed);
        if old == 0 {
            // SAFETY: `window` is a live window and `proc` lives for the process.
            let previous = unsafe { set_window_long_ptr(window, GWLP_WNDPROC, proc) };
            if previous == 0 {
                return false;
            }
            OLD_PROC.store(previous, Ordering::Relaxed);
            return true;
        }
        // A second window (a recreated bar) gets the same procedure; its old
        // procedure is the same winit one for this process.
        // SAFETY: as above.
        unsafe { set_window_long_ptr(window, GWLP_WNDPROC, proc) != 0 }
    }
}

#[cfg(not(windows))]
mod imp {
    //! Every other platform: no emblem cursor.
    pub(super) fn install() -> bool {
        false
    }
}
