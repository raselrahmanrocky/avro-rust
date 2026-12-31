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
//! `WM_SETCURSOR` itself while the pointer is inside the emblem's runtime
//! `TImage` rectangle (`3..33` x `0..30`). The cursor bitmap is the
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

/// What a native bar drag reports back to the controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeDragEvent {
    /// A left press landed on the emblem or a non-control gap in the top row.
    Press {
        /// Whether the press landed on the emblem.
        emblem: bool,
    },
    /// The system move loop ended.
    End {
        /// Whether the drag moved the window (even if it snapped back).
        moved: bool,
        /// Whether the gesture started on the emblem.
        emblem: bool,
        /// Final left edge in screen pixels.
        x: i32,
        /// Final top edge in screen pixels.
        y: i32,
    },
    /// A right click landed on the emblem or a non-control gap in the top row.
    RightClick {
        /// Whether the click landed on the emblem.
        emblem: bool,
    },
}

/// Installs the controller callback for native bar drag and right-click events.
pub fn set_handler(handler: impl Fn(NativeDragEvent) + 'static) {
    imp::set_handler(handler);
}

/// Whether a screen point is on the draggable part of the bar (emblem or a
/// non-control gap in its top row).
#[cfg(windows)]
pub(crate) fn is_draggable_screen_point(window: isize, x: i32, y: i32) -> bool {
    imp::draggable_zone_at_screen(window, x, y).is_some()
}

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicIsize, Ordering};

    use crate::topbar_position::{self, BarPosition};
    use crate::topbar_transparency::WINDOW_TITLE;

    use super::NativeDragEvent;

    /// The emblem's runtime rectangle in logical pixels: `SkinLoader.pas`
    /// places `ImgAppIcon` at `(3, 0)` with size `30x30`, matching
    /// `topbar.slint`'s `avro-icon` control.
    const EMBLEM_LEFT: i32 = 3;
    const EMBLEM_WIDTH: i32 = 30;
    const EMBLEM_HEIGHT: i32 = 30;
    /// The bar's logical top-row size, as `topbar.slint` lays it out.
    const BAR_WIDTH: i32 = 285;
    const BAR_HEIGHT: i32 = 30;

    /// `WM_SETCURSOR`.
    const WM_SETCURSOR: u32 = 0x0020;
    /// `WM_NCHITTEST`.
    const WM_NCHITTEST: u32 = 0x0084;
    /// `WM_NCLBUTTONDOWN` / `WM_NCLBUTTONDBLCLK`.
    const WM_NCLBUTTONDOWN: u32 = 0x00A1;
    const WM_NCLBUTTONDBLCLK: u32 = 0x00A3;
    /// `WM_NCRBUTTONDOWN` / `WM_NCRBUTTONUP` / `WM_NCRBUTTONDBLCLK`.
    const WM_NCRBUTTONDOWN: u32 = 0x00A4;
    const WM_NCRBUTTONUP: u32 = 0x00A5;
    const WM_NCRBUTTONDBLCLK: u32 = 0x00A6;
    /// `WM_DRAWITEM` / `WM_MEASUREITEM`: sent to the menu's owner window.
    const WM_DRAWITEM: u32 = 0x002B;
    const WM_MEASUREITEM: u32 = 0x002C;
    const WM_MENUCOMMAND: u32 = 0x0126;
    /// `WM_MENURBUTTONUP`: right click on a tracked menu row.
    const WM_MENURBUTTONUP: u32 = 0x0122;
    /// `WM_RBUTTONDOWN` / `WM_RBUTTONUP` / `WM_RBUTTONDBLCLK`.
    const WM_RBUTTONDOWN: u32 = 0x0204;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_RBUTTONDBLCLK: u32 = 0x0206;
    /// `WM_ENTERMENULOOP` / `WM_EXITMENULOOP`.
    const WM_ENTERMENULOOP: u32 = 0x0211;
    const WM_EXITMENULOOP: u32 = 0x0212;
    /// `WM_MOVING` / `WM_ENTERSIZEMOVE` / `WM_EXITSIZEMOVE`.
    const WM_MOVING: u32 = 0x0216;
    const WM_ENTERSIZEMOVE: u32 = 0x0231;
    const WM_EXITSIZEMOVE: u32 = 0x0232;
    /// `HTCLIENT`: the cursor is over the client area.
    const HTCLIENT: usize = 1;
    /// `HTCAPTION`: non-client caption hit; Windows runs its native move loop.
    const HTCAPTION: usize = 2;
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
    type Handler = Box<dyn Fn(NativeDragEvent)>;

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    /// One native move gesture started by a click on the emblem or a gap.
    #[derive(Clone, Copy)]
    struct Gesture {
        emblem: bool,
        start_x: i32,
        start_y: i32,
        grab_x: i32,
        grab_y: i32,
        current_x: i32,
        current_y: i32,
        moved: bool,
    }

    thread_local! {
        static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
        static GESTURE: RefCell<Option<Gesture>> = const { RefCell::new(None) };
    }

    fn notify(event: NativeDragEvent) {
        HANDLER.with(|slot| {
            if let Some(handler) = slot.borrow().as_ref() {
                handler(event);
            }
        });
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
        fn ReleaseCapture() -> i32;
        fn GetDpiForWindow(window: isize) -> u32;
        fn GetWindowRect(window: isize, rect: *mut Rect) -> i32;
        fn GetClientRect(window: isize, rect: *mut Rect) -> i32;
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

    /// Converts a logical x-coordinate to physical pixels for the window's DPI.
    fn scaled(value: i32, dpi: i32) -> i32 {
        // SAFETY: plain integer arithmetic.
        unsafe { MulDiv(value, dpi, 96) }
    }

    /// The window's DPI, with 96 as the fallback.
    fn window_dpi(window: isize) -> i32 {
        // SAFETY: `GetDpiForWindow` has no preconditions.
        let dpi = unsafe { GetDpiForWindow(window) };
        if dpi == 0 {
            96
        } else {
            i32::try_from(dpi).unwrap_or(96)
        }
    }

    /// Whether a logical point is on one of the interactive bar controls
    /// (everything except the emblem and the gaps between controls).
    fn is_control_logical(x: i32, y: i32) -> bool {
        if !(0..BAR_HEIGHT).contains(&y) {
            return false;
        }
        matches!(
            x,
            35..=89 | 92..=121 | 124..=153 | 156..=185 | 188..=217 | 220..=249 | 252..=281
        )
    }

    /// Whether a client point is on the emblem, or in a draggable top-row gap.
    /// Returns `None` outside the bar's top row or on an interactive control.
    fn draggable_zone_at_client(window: isize, point: Point) -> Option<bool> {
        let dpi = window_dpi(window);
        let width = scaled(BAR_WIDTH, dpi);
        let height = scaled(BAR_HEIGHT, dpi);
        if point.x < 0 || point.y < 0 || point.x >= width || point.y >= height {
            return None;
        }
        let logical_x = i32::try_from((i64::from(point.x) * 96) / i64::from(dpi)).ok()?;
        let logical_y = i32::try_from((i64::from(point.y) * 96) / i64::from(dpi)).ok()?;
        if is_control_logical(logical_x, logical_y) {
            return None;
        }
        let emblem = (EMBLEM_LEFT..EMBLEM_LEFT + EMBLEM_WIDTH).contains(&logical_x)
            && (0..EMBLEM_HEIGHT).contains(&logical_y);
        Some(emblem)
    }

    /// Whether a screen point is on the emblem (Some(true)), a draggable gap
    /// (Some(false)), or somewhere else (None).
    pub(super) fn draggable_zone_at_screen(
        window: isize,
        screen_x: i32,
        screen_y: i32,
    ) -> Option<bool> {
        let mut point = Point {
            x: screen_x,
            y: screen_y,
        };
        // SAFETY: `point` is a live out-pointer and `window` is live.
        if unsafe { ScreenToClient(window, &raw mut point) } == 0 {
            return None;
        }
        draggable_zone_at_client(window, point)
    }

    /// The screen point packed into a mouse message's `lParam`.
    fn screen_point_from_lparam(lparam: isize) -> (i32, i32) {
        let bits = lparam as usize;
        let x = (bits & 0xFFFF) as u16 as i16;
        let y = ((bits >> 16) & 0xFFFF) as u16 as i16;
        (i32::from(x), i32::from(y))
    }

    fn window_rect(window: isize) -> Option<Rect> {
        let mut rect = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `rect` is a live out-pointer and `window` is live.
        (unsafe { GetWindowRect(window, &raw mut rect) } != 0).then_some(rect)
    }

    /// Whether a `WM_RBUTTON*` message's client point is inside the bar.
    fn client_contains(window: isize, lparam: isize) -> bool {
        let (x, y) = screen_point_from_lparam(lparam);
        let mut rect = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `rect` is a live out-pointer and `window` is live.
        (unsafe { GetClientRect(window, &raw mut rect) }) != 0
            && x >= rect.left
            && x < rect.right
            && y >= rect.top
            && y < rect.bottom
    }

    fn start_gesture(window: isize, emblem: bool, screen_x: i32, screen_y: i32) {
        if let Some(rect) = window_rect(window) {
            GESTURE.with(|slot| {
                *slot.borrow_mut() = Some(Gesture {
                    emblem,
                    start_x: rect.left,
                    start_y: rect.top,
                    grab_x: screen_x - rect.left,
                    grab_y: screen_y - rect.top,
                    current_x: rect.left,
                    current_y: rect.top,
                    moved: false,
                });
            });
        }
    }

    fn call_old(window: isize, message: u32, wparam: usize, lparam: isize) -> isize {
        let old = OLD_PROC.load(Ordering::Relaxed);
        if old != 0 {
            // SAFETY: `old` is the window procedure installed before this one.
            let old: WndProc = unsafe { std::mem::transmute(old) };
            // SAFETY: forwarding this message to the previous procedure.
            unsafe { old(window, message, wparam, lparam) }
        } else {
            // SAFETY: default processing for an unhandled message.
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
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
        match message {
            // Native popups are owned by the bar window itself, so Win32 sends
            // their notifications here before Slint's procedure sees them.
            WM_ENTERMENULOOP => {
                // SAFETY: releasing capture has no precondition; a held capture
                // would leave the clicked bar button highlighted during the menu.
                let _ = unsafe { ReleaseCapture() };
            }
            WM_EXITMENULOOP => {
                // SAFETY: releasing capture has no precondition.
                let _ = unsafe { ReleaseCapture() };
                crate::topbar_transparency::invalidate_bar();
            }
            WM_MENURBUTTONUP => {
                if crate::native_menu::on_menu_right_button(window, lparam, wparam) {
                    return 0;
                }
            }
            WM_MENUCOMMAND => {
                if crate::native_menu::on_menu_command(lparam, wparam) {
                    return 0;
                }
            }
            // A right click on a native menu row reaches the owner after the
            // menu closes; forwarding that stale message to Slint would replay
            // the click on the last hovered bar control and reopen the menu.
            WM_RBUTTONDOWN | WM_RBUTTONUP | WM_RBUTTONDBLCLK => {
                if crate::topbar_transparency::native_menu_active()
                    || !client_contains(window, lparam)
                {
                    return 0;
                }
            }
            WM_MEASUREITEM => {
                if crate::native_menu::on_measure_item(lparam) {
                    return 1;
                }
            }
            WM_DRAWITEM => {
                if crate::native_menu::on_draw_item(lparam) {
                    return 1;
                }
            }
            WM_NCHITTEST => {
                let (x, y) = screen_point_from_lparam(lparam);
                // Only the non-control gaps use the native caption drag. The
                // emblem stays in the client area so Slint's touch area receives
                // hover and press, which drives its over/down plates, its hint
                // and the drag callbacks that move the bar.
                if draggable_zone_at_screen(window, x, y) == Some(false) {
                    return HTCAPTION as isize;
                }
            }
            WM_SETCURSOR => {
                let hit = lparam as usize & 0xFFFF;
                if hit == HTCLIENT || hit == HTCAPTION {
                    let mut point = Point { x: 0, y: 0 };
                    // SAFETY: the point is a live out-pointer and the window is live.
                    let inside = unsafe {
                        GetCursorPos(&raw mut point) != 0
                            && ScreenToClient(window, &raw mut point) != 0
                    };
                    if inside && draggable_zone_at_client(window, point) == Some(true) {
                        let cursor = cursor();
                        if cursor != 0 {
                            // SAFETY: the cursor was created for this process.
                            unsafe { SetCursor(cursor) };
                            return 1;
                        }
                    }
                }
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
                let (x, y) = screen_point_from_lparam(lparam);
                if draggable_zone_at_screen(window, x, y) == Some(false) {
                    start_gesture(window, false, x, y);
                    notify(NativeDragEvent::Press { emblem: false });
                    let forward = if message == WM_NCLBUTTONDBLCLK {
                        WM_NCLBUTTONDOWN
                    } else {
                        message
                    };
                    return call_old(window, forward, wparam, lparam);
                }
            }
            WM_NCRBUTTONDOWN | WM_NCRBUTTONDBLCLK => {
                let (x, y) = screen_point_from_lparam(lparam);
                if draggable_zone_at_screen(window, x, y).is_some() {
                    return 0;
                }
            }
            WM_NCRBUTTONUP => {
                let (x, y) = screen_point_from_lparam(lparam);
                if let Some(emblem) = draggable_zone_at_screen(window, x, y) {
                    notify(NativeDragEvent::RightClick { emblem });
                    return 0;
                }
            }
            WM_ENTERSIZEMOVE => {
                let active = GESTURE.with(|slot| slot.borrow().is_some());
                if !active {
                    return call_old(window, message, wparam, lparam);
                }
                if let Some(rect) = window_rect(window) {
                    GESTURE.with(|slot| {
                        if let Some(gesture) = slot.borrow_mut().as_mut() {
                            gesture.start_x = rect.left;
                            gesture.start_y = rect.top;
                            gesture.current_x = rect.left;
                            gesture.current_y = rect.top;
                            gesture.moved = false;
                        }
                    });
                }
                return 0;
            }
            WM_MOVING => {
                let active = GESTURE.with(|slot| slot.borrow().is_some());
                if active && lparam != 0 {
                    // SAFETY: `lParam` points to the live proposed RECT that
                    // Windows expects the procedure to modify in place.
                    let rect = unsafe { &mut *(lparam as *mut Rect) };
                    let size = (rect.right - rect.left, rect.bottom - rect.top);
                    let grab = GESTURE.with(|slot| {
                        slot.borrow()
                            .map(|gesture| (gesture.grab_x, gesture.grab_y))
                    });
                    let mut cursor = Point { x: 0, y: 0 };
                    // SAFETY: `cursor` is a live out-pointer.
                    let got_cursor = unsafe { GetCursorPos(&raw mut cursor) } != 0;
                    let wanted = match (got_cursor, grab) {
                        (true, Some((grab_x, grab_y))) => BarPosition {
                            x: cursor.x - grab_x,
                            y: (cursor.y - grab_y).max(0),
                        },
                        _ => BarPosition {
                            x: rect.left,
                            y: rect.top.max(0),
                        },
                    };
                    let area = topbar_position::work_area_for(wanted, size);
                    let snapped = topbar_position::snap(wanted, size, area);
                    GESTURE.with(|slot| {
                        if let Some(gesture) = slot.borrow_mut().as_mut() {
                            if wanted.x != gesture.current_x || wanted.y != gesture.current_y {
                                gesture.moved = true;
                            }
                            gesture.current_x = snapped.x;
                            gesture.current_y = snapped.y;
                        }
                    });
                    rect.left = snapped.x;
                    rect.top = snapped.y;
                    rect.right = snapped.x + size.0;
                    rect.bottom = snapped.y + size.1;
                    return 1;
                }
            }
            WM_EXITSIZEMOVE => {
                let gesture = GESTURE.with(|slot| slot.borrow_mut().take());
                if let Some(gesture) = gesture {
                    let final_rect = window_rect(window);
                    let (x, y) = final_rect
                        .map(|rect| (rect.left, rect.top))
                        .unwrap_or((gesture.current_x, gesture.current_y));
                    let moved = gesture.moved || x != gesture.start_x || y != gesture.start_y;
                    notify(NativeDragEvent::End {
                        moved,
                        emblem: gesture.emblem,
                        x,
                        y,
                    });
                    return 0;
                }
            }
            _ => {}
        }
        call_old(window, message, wparam, lparam)
    }

    pub(super) fn set_handler(handler: impl Fn(NativeDragEvent) + 'static) {
        HANDLER.with(|slot| *slot.borrow_mut() = Some(Box::new(handler)));
    }

    /// See [`super::install`].
    ///
    /// The subclass is installed even if the cursor resource cannot be created:
    /// the procedure also forwards native menu notifications for the bar window.
    pub(super) fn install() -> bool {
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
    //! Every other platform: no emblem cursor or native drag.
    use super::NativeDragEvent;

    pub(super) fn install() -> bool {
        false
    }

    pub(super) fn set_handler(_handler: impl Fn(NativeDragEvent) + 'static) {}
}
