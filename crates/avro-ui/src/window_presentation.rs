//! The standard way an Avro window is presented.
//!
//! Every window the app opens for the user — the startup splash, the Settings
//! dialog, the Layout Viewer and any dialog added later — goes through
//! [`present_avro_window`], [`present_avro_window_by_title`] or
//! [`present_avro_window_when_ready`] instead of a bare `ShowWindow`.
//! Presentation does three things in one place:
//!
//! * centers the window on the work area of the monitor that owns the Top Bar,
//!   or the monitor under the pointer when there is no bar;
//! * shows a hidden or minimized window normally;
//! * brings it to the front and gives it the keyboard focus, using the Win32
//!   foreground-input workaround when Windows refuses the first request.
//!
//! The Top Bar itself and anchored UI (menus, hints, popups) opt out of
//! centering: their position is either the user's saved drag position or the
//! anchor they belong to.

use std::time::Duration;

/// The delay between two attempts to find a window that is still being created.
const RETRY_DELAY: Duration = Duration::from_millis(30);

/// How often the pipeline looks for a freshly shown window before giving up.
///
/// The Slint/winit backend creates the native window when the event loop first
/// runs, not inside `show()`, so an immediate lookup right after showing a
/// window misses it; this covers the first second of the event loop.
const RETRIES: u8 = 30;

/// The title the Top Bar's native window carries.
pub const TOP_BAR_TITLE: &str = "Avro Top Bar";

/// A monitor rectangle in physical pixels.
#[derive(Debug, Clone, Copy)]
struct Area {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
}

/// How a window should be presented.
#[derive(Debug, Clone, Copy)]
pub struct WindowDisplayOptions {
    /// Whether to center the window on a monitor before showing it.
    pub center_on_screen: bool,
    /// Center inside the work area (excluding the taskbar) rather than the whole
    /// monitor.
    pub use_work_area: bool,
    /// The window whose monitor is the target, usually the Top Bar or the
    /// dialog's owner. `None` asks for the monitor under the pointer.
    pub parent_context: Option<isize>,
    /// Whether to bring the window to the front and give it keyboard focus.
    pub force_to_foreground: bool,
}

impl Default for WindowDisplayOptions {
    fn default() -> Self {
        Self {
            center_on_screen: true,
            use_work_area: true,
            parent_context: None,
            force_to_foreground: true,
        }
    }
}

/// Centers a window on the monitor of `parent_or_context`, or the monitor under
/// the pointer when there is no context.
///
/// `use_work_area` leaves the taskbar out of the target rectangle. Returns
/// whether the window was found and positioned.
pub fn center_window(hwnd: isize, parent_or_context: Option<isize>, use_work_area: bool) -> bool {
    imp::center_window(hwnd, parent_or_context, use_work_area)
}

/// Presents a window: optionally centers it, shows it, and brings it to the
/// foreground with keyboard focus.
///
/// Returns whether the handle was valid and the presentation ran.
pub fn present_avro_window(hwnd: isize, options: WindowDisplayOptions) -> bool {
    imp::present(hwnd, options)
}

/// Finds this process's top-level window with `title` (visible or hidden) and
/// presents it.
///
/// The native window behind a Slint component has no public Rust handle in
/// Slint 1.17, so a Slint window is addressed by the title its `.slint` file
/// gives it. Returns whether a matching window was found.
pub fn present_avro_window_by_title(title: &str, options: WindowDisplayOptions) -> bool {
    let Some(hwnd) = find_window_by_title(title) else {
        return false;
    };
    present_avro_window(hwnd, options)
}

/// Presents a window addressed by title, waiting for the backend to create it.
///
/// Slint's winit backend creates the native window only when the event loop
/// runs, so a dialog shown just before the loop starts cannot be found yet.
/// This tries now and, when the window is still missing, retries on a timer for
/// about a second. `title` must live for the whole retry window (`&'static`).
pub fn present_avro_window_when_ready(title: &'static str, options: WindowDisplayOptions) {
    present_when_ready(title, options, RETRIES);
}

fn present_when_ready(title: &'static str, options: WindowDisplayOptions, remaining: u8) {
    if present_avro_window_by_title(title, options) || remaining == 0 {
        return;
    }
    slint::Timer::single_shot(RETRY_DELAY, move || {
        present_when_ready(title, options, remaining - 1)
    });
}

/// Places a Slint window at the centered position before its native window is
/// created.
///
/// The backend creates the native window at a default cascade position, so a
/// window that is centered only after `show()` is briefly visible where the
/// backend put it. Asking Slint for the position first (it remembers the
/// request until the window exists) removes that jump. The window's own frame
/// is unknown before creation, so the position is approximate for a window with
/// a native title bar; [`present_avro_window`] still runs afterwards and makes
/// the placement exact.
pub fn place_slint_window(window: &slint::Window, options: WindowDisplayOptions) {
    if !options.center_on_screen {
        return;
    }
    let Some(area) = imp::target_area(options.parent_context, options.use_work_area) else {
        return;
    };
    let size = window.size();
    let Ok(width) = i32::try_from(size.width) else {
        return;
    };
    let Ok(height) = i32::try_from(size.height) else {
        return;
    };
    let x = area.left + (area.width - width) / 2;
    let y = area.top + (area.height - height) / 2;
    window.set_position(slint::PhysicalPosition::new(x, y));
}

/// Finds this process's top-level window with `title`, visible or hidden.
pub fn find_window_by_title(title: &str) -> Option<isize> {
    imp::find_window(title)
}

/// The Top Bar's native window, when this process has one.
///
/// A dialog centers on the monitor this window is on, so opening Settings from
/// a bar on a secondary monitor does not jump to the primary one. A standalone
/// Settings process has no bar and falls back to the pointer's monitor.
pub fn top_bar_window() -> Option<isize> {
    find_window_by_title(TOP_BAR_TITLE)
}

/// The display options a user-facing dialog uses.
pub fn dialog_options() -> WindowDisplayOptions {
    WindowDisplayOptions {
        parent_context: top_bar_window(),
        ..WindowDisplayOptions::default()
    }
}

#[cfg(windows)]
mod imp {
    //! The Win32 half of presentation.

    use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
        MonitorFromPoint, MonitorFromWindow,
    };
    use windows::Win32::System::Threading::{
        AttachThreadInput, GetCurrentProcessId, GetCurrentThreadId,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, EnumWindows, GetCursorPos, GetForegroundWindow, GetWindowRect,
        GetWindowTextW, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST,
        SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
        SetForegroundWindow, SetWindowPos, ShowWindow,
    };
    use windows::core::BOOL;

    use super::{Area, WindowDisplayOptions};

    fn handle(hwnd: isize) -> HWND {
        HWND(hwnd as *mut core::ffi::c_void)
    }

    /// One enum-windows search for this process's window with a title.
    struct Search<'a> {
        pid: u32,
        title: &'a str,
        found: HWND,
    }

    unsafe extern "system" fn visit(window: HWND, parameter: LPARAM) -> BOOL {
        // SAFETY: `EnumWindows` passes the live `Search` the caller supplied.
        let search = unsafe { &mut *(parameter.0 as *mut Search<'_>) };
        let mut pid = 0_u32;
        // SAFETY: the handle comes from the current enumeration.
        unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
        if pid != search.pid {
            return BOOL(1);
        }
        let mut buffer = [0_u16; 256];
        // SAFETY: the buffer is live for the call and its length is its width.
        let length = unsafe { GetWindowTextW(window, &mut buffer) };
        let Ok(length) = usize::try_from(length) else {
            return BOOL(1);
        };
        if length == 0 {
            return BOOL(1);
        }
        if String::from_utf16_lossy(&buffer[..length]) == search.title {
            search.found = window;
            return BOOL(0);
        }
        BOOL(1)
    }

    pub(super) fn find_window(title: &str) -> Option<isize> {
        // SAFETY: `GetCurrentProcessId` has no preconditions.
        let pid = unsafe { GetCurrentProcessId() };
        let mut search = Search {
            pid,
            title,
            found: HWND::default(),
        };
        // SAFETY: the callback and the `Search` it receives live for the call.
        unsafe {
            let _ = EnumWindows(
                Some(visit),
                LPARAM((&raw mut search).cast::<core::ffi::c_void>() as isize),
            );
        }
        (!search.found.0.is_null()).then_some(search.found.0 as isize)
    }

    fn target_monitor(parent: Option<HWND>) -> windows::Win32::Graphics::Gdi::HMONITOR {
        if let Some(parent) = parent.filter(|parent| !parent.0.is_null()) {
            // SAFETY: the parent came from a live window handle.
            return unsafe { MonitorFromWindow(parent, MONITOR_DEFAULTTONEAREST) };
        }
        let mut point = POINT::default();
        // SAFETY: `point` is a live out-value.
        if unsafe { GetCursorPos(&raw mut point) }.is_ok() {
            // SAFETY: the point came from `GetCursorPos`.
            return unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
        }
        // SAFETY: a plain point value; the fallback monitor is the primary one.
        unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) }
    }

    pub(super) fn target_area(
        parent_or_context: Option<isize>,
        use_work_area: bool,
    ) -> Option<Area> {
        let monitor = target_monitor(parent_or_context.map(handle));
        let mut info = MONITORINFO {
            cbSize: u32::try_from(std::mem::size_of::<MONITORINFO>()).unwrap_or(0),
            ..MONITORINFO::default()
        };
        // SAFETY: `info` is a live out-structure for the monitor.
        if !unsafe { GetMonitorInfoW(monitor, &raw mut info) }.as_bool() {
            return None;
        }
        let target = if use_work_area {
            info.rcWork
        } else {
            info.rcMonitor
        };
        Some(Area {
            left: target.left,
            top: target.top,
            width: target.right - target.left,
            height: target.bottom - target.top,
        })
    }

    pub(super) fn center_window(
        hwnd: isize,
        parent_or_context: Option<isize>,
        use_work_area: bool,
    ) -> bool {
        let window = handle(hwnd);
        if window.0.is_null() {
            return false;
        }
        let mut rect = RECT::default();
        // SAFETY: `rect` is a live out-value and `window` is a live handle.
        if unsafe { GetWindowRect(window, &raw mut rect) }.is_err() {
            return false;
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            return false;
        }
        let Some(area) = target_area(parent_or_context, use_work_area) else {
            return false;
        };
        let x = area.left + (area.width - width) / 2;
        let y = area.top + (area.height - height) / 2;
        // SAFETY: the handle is live and the flags keep the size and z-order.
        unsafe {
            SetWindowPos(
                window,
                None,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        }
        .is_ok()
    }

    fn activate(hwnd: HWND) {
        // SAFETY: every call below takes the live dialog handle.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            let _ = BringWindowToTop(hwnd);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            if SetForegroundWindow(hwnd).as_bool() {
                let _ = SetFocus(Some(hwnd));
                return;
            }

            let foreground = GetForegroundWindow();
            let foreground_thread = if foreground.0.is_null() {
                0
            } else {
                GetWindowThreadProcessId(foreground, None)
            };
            let current_thread = GetCurrentThreadId();
            let attached = foreground_thread != 0
                && foreground_thread != current_thread
                && AttachThreadInput(current_thread, foreground_thread, true).as_bool();

            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));

            if attached {
                let _ = AttachThreadInput(current_thread, foreground_thread, false);
            }
        }
    }

    pub(super) fn present(hwnd: isize, options: WindowDisplayOptions) -> bool {
        let window = handle(hwnd);
        if window.0.is_null() {
            return false;
        }
        // Every window presented here is a tool window: it can still be
        // activated (Settings needs the keyboard) but never receives a
        // taskbar button or an Alt+Tab entry.
        crate::window_style::apply_dialog_tool_window_styles_raw(hwnd);
        if options.center_on_screen {
            let _ = center_window(hwnd, options.parent_context, options.use_work_area);
        }
        if options.force_to_foreground {
            activate(window);
        } else {
            // SAFETY: the handle is live and the command is a plain integer.
            let _ = unsafe { ShowWindow(window, SW_SHOWNORMAL) };
        }
        true
    }
}

#[cfg(not(windows))]
mod imp {
    //! Other platforms have no Win32 presentation pipeline; the caller's own
    //! toolkit keeps its placement and focus behaviour.

    use super::{Area, WindowDisplayOptions};

    pub(super) fn find_window(_title: &str) -> Option<isize> {
        None
    }

    pub(super) fn target_area(
        _parent_or_context: Option<isize>,
        _use_work_area: bool,
    ) -> Option<Area> {
        None
    }

    pub(super) fn center_window(
        _hwnd: isize,
        _parent_or_context: Option<isize>,
        _use_work_area: bool,
    ) -> bool {
        false
    }

    pub(super) fn present(_hwnd: isize, _options: WindowDisplayOptions) -> bool {
        false
    }
}
