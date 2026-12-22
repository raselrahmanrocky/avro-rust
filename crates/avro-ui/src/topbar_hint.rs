//! The Top Bar's hover hint, in a popup window of its own.
//!
//! The original bar never draws its hint in the bar window. `TTopBar` arms a
//! timer on the control's `MouseEnter` (`Application.HintPause`, 500 ms) and
//! then shows a VCL `THintWindow` at the pointer, `CursorHeightMargin` below it,
//! with the hint text as its caption (`uTopBar.pas`: `ArmHoverHint`,
//! `HoverHintTimerTimer`, `InitHints`). The window hides on `MouseLeave`, on
//! `MouseDown`, or after `Application.HintHidePause` (2,500 ms). Because the hint
//! has its own window it is as wide as its text and is never clipped to the
//! bar's 285 px, which is what the user sees in the Delphi app.
//!
//! On Windows the hint is a small popup window painted with GDI using the same
//! `lfStatusFont` and `DrawText` flags as `THintWindow`:
//!
//! * background white, 1 px border (`#B4B4B4` top/left, `#646464` bottom/right),
//!   with the system drop shadow;
//! * size `text width + 6` by `text height + 6`, and text at `(3, 3)` in black;
//! * owned by nobody, `WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE`,
//!   shown with `SW_SHOWNOACTIVATE` and hit-test transparent, so it never takes
//!   focus and never swallows a click.
//!
//! Off Windows there is no popup; the window is a no-op. The pure placement
//! helper stays available so the clamping rules are still tested everywhere.

use std::cell::RefCell;

/// Delay from the pointer entering a control to its hint (VCL `HintPause`).
pub const HINT_PAUSE_MS: u64 = 500;

/// Time a hint stays on screen (VCL `HintHidePause` = `HintPause * 5`).
pub const HINT_HIDE_PAUSE_MS: u64 = 2500;

/// The cursor's tail is this many pixels tall for the standard arrow at 96 DPI.
///
/// `TScreen.GetCursorHeightMargin` scans the active cursor's bit mask; the
/// stock arrow on Windows 11 answers 19.
pub const ARROW_CURSOR_MARGIN: i32 = 19;

/// The same margin for Delphi's `crMultiDrag` cursor (the emblem's cursor).
///
/// Its stacked pages reach further below the hotspot than the arrow, which is
/// why the logo's hint sits lower than the other hints in the original bar.
pub const DRAG_CURSOR_MARGIN: i32 = 29;

/// Places a hint of `width` x `height` with its top-left at `(left, top)` and
/// keeps it inside `monitor` (`left, top, right, bottom`), the way VCL's
/// `THintWindow.ActivateHint` does.
///
/// The hint is shrunk to the monitor if it is larger, pulled back from the
/// right and bottom edges, and never allowed to leave the monitor's top or
/// left edge.
#[must_use]
pub fn place(
    left: i32,
    top: i32,
    mut width: i32,
    mut height: i32,
    monitor: (i32, i32, i32, i32),
) -> (i32, i32, i32, i32) {
    let (monitor_left, monitor_top, monitor_right, monitor_bottom) = monitor;
    let monitor_width = monitor_right - monitor_left;
    let monitor_height = monitor_bottom - monitor_top;
    if width > monitor_width {
        width = monitor_width;
    }
    if height > monitor_height {
        height = monitor_height;
    }
    let mut x = left;
    let mut y = top;
    if y + height > monitor_top + monitor_height {
        y = (monitor_top + monitor_height) - height;
    }
    if x + width > monitor_left + monitor_width {
        x = (monitor_left + monitor_width) - width;
    }
    if x < monitor_left {
        x = monitor_left;
    }
    if y + height < monitor_top {
        y = monitor_top;
    }
    (x, y, width, height)
}

/// The popup hint window, created on first use and reused afterwards.
pub struct HintWindow {
    inner: RefCell<imp::Hint>,
}

impl HintWindow {
    /// A hint window that is not shown yet.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: RefCell::new(imp::Hint::new()),
        }
    }

    /// Shows `text` just below the pointer.
    ///
    /// `drag_cursor` picks the larger bottom margin of the emblem's
    /// `crMultiDrag` cursor. The caller has already checked the hint pause.
    pub fn show(&self, text: &str, drag_cursor: bool) {
        self.inner.borrow_mut().show(text, drag_cursor);
    }

    /// Takes the hint off screen.
    pub fn hide(&self) {
        self.inner.borrow().hide();
    }
}

impl Default for HintWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for HintWindow {
    fn drop(&mut self) {
        self.inner.borrow_mut().destroy();
    }
}

#[cfg(windows)]
mod imp {
    //! The Win32 half: a GDI-painted popup that mirrors VCL's `THintWindow`.

    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::{null, null_mut};
    use std::sync::OnceLock;

    /// `GetStockObject` white brush.
    const WHITE_BRUSH: i32 = 0;
    /// `GetStockObject` default GUI font, used only if the status font fails.
    const DEFAULT_GUI_FONT: i32 = 17;
    /// `WM_PAINT`.
    const WM_PAINT: u32 = 0x000F;
    /// `WM_ERASEBKGND`.
    const WM_ERASEBKGND: u32 = 0x0014;
    /// `WM_NCHITTEST`.
    const WM_NCHITTEST: u32 = 0x0084;
    /// `HTTRANSPARENT`: let pointer input pass through the hint.
    const HTTRANSPARENT: isize = -1;
    /// `WS_POPUP`.
    const WS_POPUP: u32 = 0x8000_0000;
    /// `WS_EX_TOPMOST`.
    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    /// `WS_EX_TOOLWINDOW`: no taskbar button, not in Alt+Tab.
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    /// `WS_EX_NOACTIVATE`: showing it must not pull focus from the host app.
    const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
    /// `CS_DROPSHADOW`: the system drop shadow `THintWindow` asks for.
    const CS_DROPSHADOW: u32 = 0x0002_0000;
    /// `CS_SAVEBITS`: also what `THintWindow.CreateParams` sets.
    const CS_SAVEBITS: u32 = 0x0000_0800;
    /// `DT_LEFT`.
    const DT_LEFT: u32 = 0x0000_0000;
    /// `DT_WORDBREAK`.
    const DT_WORDBREAK: u32 = 0x0000_0010;
    /// `DT_CALCRECT`.
    const DT_CALCRECT: u32 = 0x0000_0400;
    /// `DT_NOPREFIX`.
    const DT_NOPREFIX: u32 = 0x0000_0800;
    /// `SPI_GETNONCLIENTMETRICS`.
    const SPI_GETNONCLIENTMETRICS: u32 = 0x0029;
    /// `MONITOR_DEFAULTTONEAREST`.
    const MONITOR_DEFAULTTONEAREST: u32 = 2;
    /// `SW_HIDE`.
    const SW_HIDE: i32 = 0;
    /// `SW_SHOWNOACTIVATE`.
    const SW_SHOWNOACTIVATE: i32 = 4;
    /// `HWND_TOPMOST`.
    const HWND_TOPMOST: isize = -1;
    /// `SWP_NOACTIVATE`.
    const SWP_NOACTIVATE: u32 = 0x0010;
    /// `SWP_NOOWNERZORDER`.
    const SWP_NOOWNERZORDER: u32 = 0x0200;
    /// `TRANSPARENT` text background mode.
    const TRANSPARENT: i32 = 1;

    /// The window class name, UTF-16 with its NUL.
    const CLASS_NAME: [u16; 15] = [
        b'A' as u16,
        b'v' as u16,
        b'r' as u16,
        b'o' as u16,
        b'T' as u16,
        b'o' as u16,
        b'p' as u16,
        b'B' as u16,
        b'a' as u16,
        b'r' as u16,
        b'H' as u16,
        b'i' as u16,
        b'n' as u16,
        b't' as u16,
        0,
    ];

    #[repr(C)]
    #[derive(Clone, Copy)]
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

    #[repr(C)]
    struct PaintStruct {
        hdc: isize,
        erase: i32,
        paint: Rect,
        restore: i32,
        inc_update: i32,
        reserved: [u8; 32],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct LogFontW {
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u8,
        underline: u8,
        strike_out: u8,
        char_set: u8,
        out_precision: u8,
        clip_precision: u8,
        quality: u8,
        pitch_and_family: u8,
        face_name: [u16; 32],
    }

    #[repr(C)]
    struct NonClientMetricsW {
        cb_size: u32,
        border_width: i32,
        scroll_width: i32,
        scroll_height: i32,
        caption_width: i32,
        caption_height: i32,
        caption_font: LogFontW,
        sm_caption_width: i32,
        sm_caption_height: i32,
        sm_caption_font: LogFontW,
        menu_width: i32,
        menu_height: i32,
        menu_font: LogFontW,
        status_font: LogFontW,
        message_font: LogFontW,
        padded_border_width: i32,
    }

    #[repr(C)]
    struct MonitorInfo {
        cb_size: u32,
        monitor: Rect,
        work: Rect,
        flags: u32,
    }

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        wnd_proc: Option<unsafe extern "system" fn(isize, u32, usize, isize) -> isize>,
        cls_extra: i32,
        wnd_extra: i32,
        instance: isize,
        icon: isize,
        cursor: isize,
        background: isize,
        menu_name: *const u16,
        class_name: *const u16,
        icon_small: isize,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterClassExW(class: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: isize,
            menu: isize,
            instance: isize,
            parameter: *mut c_void,
        ) -> isize;
        fn DestroyWindow(window: isize) -> i32;
        fn DefWindowProcW(window: isize, message: u32, wparam: usize, lparam: isize) -> isize;
        fn ShowWindow(window: isize, command: i32) -> i32;
        fn SetWindowPos(
            window: isize,
            after: isize,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            flags: u32,
        ) -> i32;
        fn SetWindowTextW(window: isize, text: *const u16) -> i32;
        fn GetWindowTextLengthW(window: isize) -> i32;
        fn GetWindowTextW(window: isize, buffer: *mut u16, length: i32) -> i32;
        fn InvalidateRect(window: isize, rect: *const Rect, erase: i32) -> i32;
        fn UpdateWindow(window: isize) -> i32;
        fn BeginPaint(window: isize, paint: *mut c_void) -> isize;
        fn EndPaint(window: isize, paint: *const c_void) -> i32;
        fn GetClientRect(window: isize, rect: *mut Rect) -> i32;
        fn FillRect(hdc: isize, rect: *const Rect, brush: isize) -> i32;
        fn GetDC(window: isize) -> isize;
        fn ReleaseDC(window: isize, hdc: isize) -> i32;
        fn SelectObject(hdc: isize, object: isize) -> isize;
        fn DeleteObject(object: isize) -> i32;
        fn GetStockObject(index: i32) -> isize;
        fn CreateSolidBrush(color: u32) -> isize;
        fn CreateFontIndirectW(font: *const LogFontW) -> isize;
        fn DrawTextW(hdc: isize, text: *const u16, count: i32, rect: *mut Rect, format: u32)
        -> i32;
        fn SetBkMode(hdc: isize, mode: i32) -> i32;
        fn SetTextColor(hdc: isize, color: u32) -> u32;
        fn GetCursorPos(point: *mut Point) -> i32;
        fn MonitorFromPoint(point: Point, flags: u32) -> isize;
        fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
        fn SystemParametersInfoW(action: u32, param: u32, data: *mut c_void, win_ini: u32) -> i32;
        fn GetDpiForSystem() -> u32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
        fn MulDiv(number: i32, numerator: i32, denominator: i32) -> i32;
    }

    /// `RGB(r, g, b)` as `COLORREF`.
    fn rgb(r: u8, g: u8, b: u8) -> u32 {
        u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16)
    }

    /// Registers the hint window class once per process.
    fn ensure_class() -> bool {
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        *REGISTERED.get_or_init(|| {
            // SAFETY: `GetModuleHandleW(NULL)` asks for this process's module.
            let instance = unsafe { GetModuleHandleW(null()) };
            let class = WndClassExW {
                cb_size: u32::try_from(size_of::<WndClassExW>()).unwrap_or(0),
                style: CS_DROPSHADOW | CS_SAVEBITS,
                wnd_proc: Some(hint_proc),
                cls_extra: 0,
                wnd_extra: 0,
                instance,
                icon: 0,
                cursor: 0,
                background: 0,
                menu_name: null(),
                class_name: CLASS_NAME.as_ptr(),
                icon_small: 0,
            };
            // SAFETY: `class` is a live, fully initialised WNDCLASSEXW.
            unsafe { RegisterClassExW(&raw const class) != 0 }
        })
    }

    /// The status font `Screen.HintFont` is built from (`NONCLIENTMETRICS.lfStatusFont`).
    fn status_font() -> isize {
        static FONT: OnceLock<isize> = OnceLock::new();
        *FONT.get_or_init(|| {
            // SAFETY: an all-zero NONCLIENTMETRICS is valid once `cb_size` is set.
            let mut metrics: NonClientMetricsW = unsafe { std::mem::zeroed() };
            metrics.cb_size = u32::try_from(size_of::<NonClientMetricsW>()).unwrap_or(0);
            // SAFETY: `metrics` is a live struct of `cb_size` bytes.
            let ok = unsafe {
                SystemParametersInfoW(
                    SPI_GETNONCLIENTMETRICS,
                    metrics.cb_size,
                    (&raw mut metrics).cast::<c_void>(),
                    0,
                )
            };
            if ok != 0 {
                // SAFETY: `status_font` is a live LOGFONTW inside `metrics`.
                let font = unsafe { CreateFontIndirectW(&raw const metrics.status_font) };
                if font != 0 {
                    return font;
                }
            }
            // SAFETY: a stock-object index has no preconditions.
            unsafe { GetStockObject(DEFAULT_GUI_FONT) }
        })
    }

    /// Measures `text` with the hint font; the result includes no padding.
    fn measure(text: &str, max_width: i32) -> (i32, i32) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: the desktop DC has no owner and must be released.
        let hdc = unsafe { GetDC(0) };
        if hdc == 0 {
            return (0, 0);
        }
        // SAFETY: `hdc` is a live DC and the font is a live GDI object.
        let old = unsafe { SelectObject(hdc, status_font()) };
        let mut rect = Rect {
            left: 0,
            top: 0,
            right: max_width,
            bottom: 0,
        };
        // SAFETY: the text and the rect outlive the call; the font is selected.
        unsafe {
            DrawTextW(
                hdc,
                wide.as_ptr(),
                i32::try_from(wide.len()).unwrap_or(0),
                &raw mut rect,
                DT_CALCRECT | DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
            );
        }
        // SAFETY: the font and the DC are the ones acquired above.
        unsafe {
            SelectObject(hdc, old);
            ReleaseDC(0, hdc);
        }
        (rect.right - rect.left, rect.bottom - rect.top)
    }

    /// The monitor containing `(x, y)`, as `(left, top, right, bottom)`.
    fn monitor_rect(x: i32, y: i32) -> (i32, i32, i32, i32) {
        // SAFETY: `MonitorFromPoint` has no preconditions.
        let monitor = unsafe { MonitorFromPoint(Point { x, y }, MONITOR_DEFAULTTONEAREST) };
        if monitor != 0 {
            // SAFETY: an all-zero MONITORINFO is valid once `cb_size` is set.
            let mut info: MonitorInfo = unsafe { std::mem::zeroed() };
            info.cb_size = u32::try_from(size_of::<MonitorInfo>()).unwrap_or(0);
            // SAFETY: `info` is a live struct of `cb_size` bytes.
            if unsafe { GetMonitorInfoW(monitor, &raw mut info) } != 0 {
                return (
                    info.monitor.left,
                    info.monitor.top,
                    info.monitor.right,
                    info.monitor.bottom,
                );
            }
        }
        // SAFETY: `GetSystemMetrics` with these indices has no preconditions.
        let width = unsafe { GetSystemMetrics(0) };
        let height = unsafe { GetSystemMetrics(1) };
        (0, 0, width, height)
    }

    /// The bottom margin of the cursor under the pointer, in physical pixels.
    fn cursor_margin(drag_cursor: bool) -> i32 {
        let margin = if drag_cursor {
            super::DRAG_CURSOR_MARGIN
        } else {
            super::ARROW_CURSOR_MARGIN
        };
        // SAFETY: `GetDpiForSystem` has no preconditions.
        let dpi = unsafe { GetDpiForSystem() };
        if dpi == 0 {
            margin
        } else {
            // SAFETY: plain integer arithmetic.
            unsafe { MulDiv(margin, i32::try_from(dpi).unwrap_or(96), 96) }
        }
    }

    /// Draws the white panel, its 1 px 3D border and the caption.
    unsafe fn paint(window: isize) {
        // SAFETY: an all-zero PAINTSTRUCT is valid before `BeginPaint`.
        let mut paint: PaintStruct = unsafe { std::mem::zeroed() };
        // SAFETY: `paint` is a live out-pointer and `window` is a live HWND.
        let hdc = unsafe { BeginPaint(window, (&raw mut paint).cast::<c_void>()) };
        if hdc == 0 {
            return;
        }
        let mut client = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `client` is a live out-pointer.
        unsafe { GetClientRect(window, &raw mut client) };
        let width = client.right - client.left;
        let height = client.bottom - client.top;
        if width > 0 && height > 0 {
            let full = Rect {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            // SAFETY: the stock brush lives for the process and `full` is valid.
            let white = unsafe { GetStockObject(WHITE_BRUSH) };
            unsafe { FillRect(hdc, &raw const full, white) };
            // SAFETY: the brushes and rects are valid for the calls.
            unsafe {
                let light = CreateSolidBrush(rgb(0xB4, 0xB4, 0xB4));
                let dark = CreateSolidBrush(rgb(0x64, 0x64, 0x64));
                let top_band = Rect {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: 1,
                };
                let left_band = Rect {
                    left: 0,
                    top: 0,
                    right: 1,
                    bottom: height,
                };
                let bottom_band = Rect {
                    left: 0,
                    top: height - 1,
                    right: width,
                    bottom: height,
                };
                let right_band = Rect {
                    left: width - 1,
                    top: 0,
                    right: width,
                    bottom: height,
                };
                FillRect(hdc, &raw const top_band, light);
                FillRect(hdc, &raw const left_band, light);
                FillRect(hdc, &raw const bottom_band, dark);
                FillRect(hdc, &raw const right_band, dark);
                DeleteObject(light);
                DeleteObject(dark);
            }
            // SAFETY: the length query and the buffer match; the text is stored
            // on our own window by `SetWindowTextW`.
            let length = unsafe { GetWindowTextLengthW(window) };
            if length > 0 {
                let mut buffer = vec![0_u16; usize::try_from(length + 1).unwrap_or(1)];
                // SAFETY: `buffer` has room for `length + 1` UTF-16 units.
                let count = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), length + 1) };
                // SAFETY: the DC, font, colours and rects are valid.
                unsafe {
                    let old = SelectObject(hdc, status_font());
                    SetBkMode(hdc, TRANSPARENT);
                    SetTextColor(hdc, 0);
                    let mut text = Rect {
                        left: 3,
                        top: 3,
                        right: width - 1,
                        bottom: height - 1,
                    };
                    DrawTextW(
                        hdc,
                        buffer.as_ptr(),
                        count,
                        &raw mut text,
                        DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
                    );
                    SelectObject(hdc, old);
                }
            }
        }
        // SAFETY: `paint` was filled by `BeginPaint` for this `hdc`.
        unsafe { EndPaint(window, (&raw const paint).cast::<c_void>()) };
    }

    /// The window procedure: paints the panel and lets pointer input through.
    unsafe extern "system" fn hint_proc(
        window: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        match message {
            WM_NCHITTEST => HTTRANSPARENT,
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                // SAFETY: `window` is the live window `WM_PAINT` arrived on.
                unsafe { paint(window) };
                0
            }
            _ => {
                // SAFETY: forwarding an unhandled message to the default proc.
                unsafe { DefWindowProcW(window, message, wparam, lparam) }
            }
        }
    }

    /// The Win32 hint window.
    pub(super) struct Hint {
        window: isize,
    }

    impl Hint {
        pub(super) fn new() -> Self {
            Self { window: 0 }
        }

        /// Creates the window on first use and returns its handle.
        fn ensure(&mut self) -> isize {
            if self.window != 0 {
                return self.window;
            }
            if !ensure_class() {
                return 0;
            }
            // SAFETY: `GetModuleHandleW(NULL)` asks for this process's module.
            let instance = unsafe { GetModuleHandleW(null()) };
            let empty = [0_u16];
            // SAFETY: the class is registered, and all pointers are valid.
            let window = unsafe {
                CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    CLASS_NAME.as_ptr(),
                    empty.as_ptr(),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    instance,
                    null_mut(),
                )
            };
            if window != 0 {
                self.window = window;
            }
            self.window
        }

        /// See [`super::HintWindow::show`].
        pub(super) fn show(&mut self, text: &str, drag_cursor: bool) {
            let window = self.ensure();
            if window == 0 {
                return;
            }
            // SAFETY: `GetCursorPos` writes into a live POINT.
            let mut cursor = Point { x: 0, y: 0 };
            let got_cursor = unsafe { GetCursorPos(&raw mut cursor) } != 0;
            let (cursor_x, cursor_y) = if got_cursor {
                (cursor.x, cursor.y)
            } else {
                (0, 0)
            };
            let anchor_y = cursor_y + cursor_margin(drag_cursor);
            let monitor = monitor_rect(cursor_x, anchor_y);
            let max_width = (monitor.2 - monitor.0).max(1);
            let (text_width, text_height) = measure(text, max_width);
            let (x, y, width, height) =
                super::place(cursor_x, anchor_y, text_width + 6, text_height + 6, monitor);
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: `window` is live, the text is NUL-terminated and the
            // position/size are plain integers.
            unsafe {
                SetWindowTextW(window, wide.as_ptr());
                SetWindowPos(
                    window,
                    HWND_TOPMOST,
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
                ShowWindow(window, SW_SHOWNOACTIVATE);
                InvalidateRect(window, null(), 1);
                UpdateWindow(window);
            }
        }

        /// See [`super::HintWindow::hide`].
        pub(super) fn hide(&self) {
            if self.window != 0 {
                // SAFETY: the handle belongs to this hint window and is live.
                unsafe { ShowWindow(self.window, SW_HIDE) };
            }
        }

        /// Destroys the window when the owner goes away.
        pub(super) fn destroy(&mut self) {
            if self.window != 0 {
                // SAFETY: the handle belongs to this hint window.
                unsafe { DestroyWindow(self.window) };
                self.window = 0;
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    //! Every other platform: the popup hint does nothing.

    /// Stand-in for the Windows hint window.
    pub(super) struct Hint;

    impl Hint {
        pub(super) fn new() -> Self {
            Self
        }

        pub(super) fn show(&mut self, _text: &str, _drag_cursor: bool) {}

        pub(super) fn hide(&self) {}

        pub(super) fn destroy(&mut self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hint_keeps_its_anchor_inside_the_monitor() {
        let monitor = (0, 0, 1920, 1080);
        assert_eq!(
            place(1272, 34, 266, 21, monitor),
            (1272, 34, 266, 21),
            "an interior hint does not move"
        );
        assert_eq!(
            place(1900, 34, 266, 21, monitor),
            (1654, 34, 266, 21),
            "the right edge is pulled back"
        );
        assert_eq!(
            place(100, 1070, 266, 21, monitor),
            (100, 1059, 266, 21),
            "the bottom edge is pulled up"
        );
        assert_eq!(
            place(-20, -30, 120, 36, monitor),
            (0, -30, 120, 36),
            "VCL pulls the hint down only when its bottom is above the monitor"
        );
        assert_eq!(
            place(-20, -60, 120, 36, monitor),
            (0, 0, 120, 36),
            "a hint entirely above the monitor lands on its top edge"
        );
        assert_eq!(
            place(10, 20, 3000, 36, monitor),
            (0, 20, 1920, 36),
            "a hint wider than the monitor is clipped to it"
        );
    }
}
