//! The candidate window: the suggestion list drawn beside the caret.
//!
//! The window is one popup per text service, created on the apartment thread
//! that owns the TSF thread manager, and it is never activated: keys keep going
//! to the host, so the key sink owns selection and commit, and a mouse click
//! only reports the row it hit. Its position comes from the host itself, from
//! ITfContextView::GetTextExt on the selection, probed again on every keystroke
//! and on a short timer, so the list follows the caret when the document
//! scrolls or the layout moves under it.
//!
//! Nothing here decides a word: the items are the strings the session's
//! suggestion already ranked.

use std::mem::ManuallyDrop;
use std::sync::{Arc, Mutex as StdMutex, OnceLock, Weak};

use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLIP_DEFAULT_PRECIS, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT,
    COLOR_WINDOW, COLOR_WINDOWTEXT, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET,
    DEFAULT_QUALITY, DeleteObject, EndPaint, FillRect, GetDC, GetDeviceCaps, GetMonitorInfoW,
    GetSysColor, GetTextExtentPoint32W, HFONT, HGDIOBJ, InvalidateRect, LOGPIXELSY,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MapWindowPoints, MonitorFromRect, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT, TextOutW,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::TextServices::{
    ITfContext, ITfEditSession, ITfEditSession_Impl, TF_CONTEXT_EDIT_CONTEXT_FLAGS, TF_ES_READ,
    TF_ES_SYNC, TF_SELECTION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GUITHREADINFO, GWLP_USERDATA, GetClientRect,
    GetGUIThreadInfo, GetWindowLongPtrW, HWND_TOPMOST, IDC_ARROW, KillTimer, LoadCursorW,
    MA_NOACTIVATE, RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_ERASEBKGND, WM_LBUTTONUP, WM_MOUSEACTIVATE,
    WM_NCDESTROY, WM_PAINT, WM_TIMER, WNDCLASSEXW, WS_BORDER, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, Result, implement};

use super::service::State;

/// Identifies the reposition timer inside the popup window.
const TIMER_REPOSITION: usize = 1;
/// How often the anchor is re-probed while the list is up, in milliseconds.
const REPOSITION_MS: u32 = 200;
/// Horizontal padding inside the popup, in DIP.
const PADDING: i32 = 8;
/// The widest the list may get before the text is clipped, in DIP.
const MAX_WIDTH: i32 = 420;
/// The font size, in DIP.
const FONT_SIZE: i32 = 16;
/// The serial number font size, in DIP: smaller than the candidate text so it
/// stays a quiet index instead of competing with the word.
const SERIAL_FONT_SIZE: i32 = 12;
/// The space between the serial number column and the candidate text, in DIP.
const SERIAL_GAP: i32 = 8;
/// The margin below the tallest sign stack, in DIP.
const ROW_MARGIN: i32 = 12;
/// The window class the popup registers.
const CLASS_NAME: &str = "AvroTsfCandidates";

/// The row the keyboard or the mouse moves to, wrapping at both ends.
#[must_use]
pub(crate) fn stepped(current: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let len = len as isize;
    let next = (current as isize + delta).rem_euclid(len);
    next as usize
}

/// Keeps a popup of size next to the caret and inside the work area.
#[must_use]
pub(crate) fn place(anchor: &RECT, size: (i32, i32), work: &RECT) -> (i32, i32) {
    let mut x = anchor.left;
    let mut y = anchor.bottom + 4;
    if x + size.0 > work.right {
        x = work.right - size.0;
    }
    if x < work.left {
        x = work.left;
    }
    if y + size.1 > work.bottom {
        // No room below the caret: sit above the line instead.
        y = anchor.top - size.1 - 4;
    }
    if y < work.top {
        y = work.top;
    }
    (x, y)
}

/// A context that may cross an apartment boundary.
struct SendContext(ITfContext);

// SAFETY: TSF hands the context to the same apartment, and every call this
// module makes happens on the thread that owns it.
unsafe impl Send for SendContext {}
// SAFETY: as above.
unsafe impl Sync for SendContext {}

/// One read-only edit session that answers where the caret is.
#[implement(ITfEditSession)]
struct AnchorProbe {
    context: SendContext,
    rect: Arc<StdMutex<Option<RECT>>>,
}

impl ITfEditSession_Impl for AnchorProbe_Impl {
    fn DoEditSession(&self, ec: u32) -> Result<()> {
        let context = &self.context.0;
        // SAFETY: the context is live inside its own edit session and the
        // active view belongs to the same thread.
        let view = unsafe { context.GetActiveView() }?;
        let mut selection = [TF_SELECTION::default()];
        let mut fetched = 0u32;
        // SAFETY: the array is a writable slice of length one.
        unsafe { context.GetSelection(ec, 0, &mut selection, &mut fetched)? };
        let mut rect = RECT::default();
        let mut clipped = BOOL(0);
        let mut found = false;
        if fetched > 0 {
            // SAFETY: GetSelection filled the slot for this count.
            if let Some(range) = selection[0].range.as_ref() {
                // SAFETY: the range belongs to this context and the cookie is
                // the one the framework passed in.
                found = unsafe { view.GetTextExt(ec, range, &mut rect, &mut clipped) }.is_ok();
            }
            // SAFETY: the reference in the slot was initialized exactly once.
            unsafe { ManuallyDrop::drop(&mut selection[0].range) };
        }
        if !found || rect.bottom <= rect.top {
            // SAFETY: the view is live and answers with its own rectangle.
            let Ok(screen) = (unsafe { view.GetScreenExt() }) else {
                return Ok(());
            };
            if screen.bottom <= screen.top {
                return Ok(());
            }
            rect = screen;
        }
        if let Ok(mut slot) = self.rect.lock() {
            *slot = Some(rect);
        }
        Ok(())
    }
}

/// Asks the host where the caret is, in screen pixels.
///
/// The window manager's caret is free to read, so it is asked first: a
/// synchronous TSF edit session costs a host like Word tens of milliseconds,
/// which is too much on a key. The context view is the fallback for hosts that
/// draw no caret window (WPF, for one).
pub(crate) fn probe_anchor(context: &ITfContext, tid: u32) -> Option<RECT> {
    if let Some(caret) = thread_caret() {
        return Some(caret);
    }
    let rect = Arc::new(StdMutex::new(None));
    let probe: ITfEditSession = AnchorProbe {
        context: SendContext(context.clone()),
        rect: Arc::clone(&rect),
    }
    .into();
    let flags = TF_CONTEXT_EDIT_CONTEXT_FLAGS(TF_ES_SYNC.0 | TF_ES_READ.0);
    // SAFETY: the context is live and the session is kept alive across the call.
    let _ = unsafe { context.RequestEditSession(tid, &probe, flags) };
    rect.lock().ok().and_then(|slot| *slot)
}

/// The caret rectangle the focused window reports for this thread.
fn thread_caret() -> Option<RECT> {
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure is writable and its size field is set.
    if unsafe { GetGUIThreadInfo(0, &mut info) }.is_err() {
        return None;
    }
    if info.hwndCaret.0.is_null() || info.rcCaret.bottom <= info.rcCaret.top {
        return None;
    }
    let mut points = [
        POINT {
            x: info.rcCaret.left,
            y: info.rcCaret.top,
        },
        POINT {
            x: info.rcCaret.right,
            y: info.rcCaret.bottom,
        },
    ];
    // SAFETY: both points are live and the handles name the caret window and
    // the screen, so the call maps client coordinates to screen coordinates.
    let _ = unsafe { MapWindowPoints(Some(info.hwndCaret), None, &mut points) };
    Some(RECT {
        left: points[0].x,
        top: points[0].y,
        right: points[1].x,
        bottom: points[1].y,
    })
}

/// The data the popup window paints and the mouse handler commits with.
struct WindowData {
    items: Vec<String>,
    selected: usize,
    anchor: RECT,
    font: HFONT,
    serial_font: HFONT,
    font_height: i32,
    row_height: i32,
    /// Width of the serial number column, in pixels, measured once per list so
    /// every candidate starts at the same X.
    serial_width: i32,
    size: (i32, i32),
    context: SendContext,
    tid: u32,
    id: usize,
    service: Weak<StdMutex<State>>,
    timer: bool,
}

impl WindowData {
    fn new(context: &ITfContext, tid: u32, id: usize, service: &Arc<StdMutex<State>>) -> Self {
        Self {
            items: Vec::new(),
            selected: 0,
            anchor: RECT::default(),
            font: create_font(FONT_SIZE),
            serial_font: create_font(SERIAL_FONT_SIZE),
            font_height: 0,
            row_height: 0,
            serial_width: 0,
            size: (0, 0),
            context: SendContext(context.clone()),
            tid,
            id,
            service: Arc::downgrade(service),
            timer: false,
        }
    }

    fn measure(&mut self) {
        // SAFETY: a screen DC is valid for the lifetime of the measurement.
        let dc = unsafe { GetDC(Option::<HWND>::None) };
        if dc.is_invalid() {
            self.serial_width = SERIAL_GAP;
            self.row_height = 24;
            self.size = (120, 24 * self.items.len() as i32 + 2);
            return;
        }
        // The font is a real-height one built from `FONT_SIZE` and the same
        // DPI, so everything below is already in pixels: scaling the row height
        // a second time makes it too tall for the text, and at 125% the rows no
        // longer line up with the caret the user clicks.
        let scale = |value: i32| value;
        // SAFETY: the DC is live and the font belongs to this window.
        let old = unsafe { SelectObject(dc, HGDIOBJ::from(self.font)) };
        let mut width = scale(PADDING * 2);
        let mut height = scale(FONT_SIZE);
        for item in &self.items {
            let wide: Vec<u16> = item.encode_utf16().collect();
            let mut size = SIZE::default();
            // SAFETY: the string and the size are both live for the call.
            if unsafe { GetTextExtentPoint32W(dc, &wide, &mut size) }.as_bool() {
                width = width.max(size.cx + scale(PADDING * 2));
                height = height.max(size.cy);
            }
        }
        // The serial column is measured in its own smaller font; its width is
        // the widest number the list can show, so the column never jumps as
        // the list grows or shrinks.
        let serial_width = {
            // SAFETY: the DC is live and the serial font belongs to this window.
            let serial_old = unsafe { SelectObject(dc, HGDIOBJ::from(self.serial_font)) };
            let label = self.items.len().max(2).to_string();
            let wide: Vec<u16> = label.encode_utf16().collect();
            let mut size = SIZE::default();
            // SAFETY: the string and the size are both live for the call.
            let measured = unsafe { GetTextExtentPoint32W(dc, &wide, &mut size) }.as_bool();
            // SAFETY: the previous font is restored before the DC is released.
            unsafe { SelectObject(dc, serial_old) };
            if measured {
                size.cx.max(scale(SERIAL_FONT_SIZE))
            } else {
                scale(SERIAL_FONT_SIZE)
            }
        };
        self.serial_width = serial_width + scale(SERIAL_GAP);
        width += self.serial_width;
        // SAFETY: the objects were created above and are restored now.
        unsafe {
            SelectObject(dc, old);
            ReleaseDC(Option::<HWND>::None, dc);
        }
        // A real-height font's cell is taller than its line, so the row gains a
        // scaled margin instead of the difference in the hinting. Bengali
        // stacked signs sit below the baseline, so the list gets a roomier row
        // than a Latin one would need.
        self.font_height = height.max(FONT_SIZE * screen_dpi() / 96);
        self.row_height = self.font_height + scale(ROW_MARGIN);
        self.size = (
            width.min(scale(MAX_WIDTH)),
            self.row_height * self.items.len() as i32 + 2,
        );
    }
}

impl Drop for WindowData {
    fn drop(&mut self) {
        // SAFETY: the fonts were created by CreateFontW and are owned here.
        unsafe {
            let _ = DeleteObject(HGDIOBJ::from(self.font));
            let _ = DeleteObject(HGDIOBJ::from(self.serial_font));
        }
    }
}

/// The DPI of the screen the list is drawn on; 96 when there is no screen DC.
fn screen_dpi() -> i32 {
    // SAFETY: a screen DC is valid for the lifetime of the query.
    let dc = unsafe { GetDC(Option::<HWND>::None) };
    if dc.is_invalid() {
        return 96;
    }
    let dpi = unsafe { GetDeviceCaps(Some(dc), LOGPIXELSY) };
    // SAFETY: the DC was taken above and is released here.
    unsafe { ReleaseDC(Option::<HWND>::None, dc) };
    dpi.max(96)
}

/// Creates a list font at `size` DIP, falling back to the system face when the
/// Bengali UI face is missing.
fn create_font(size: i32) -> HFONT {
    let height = -(size * screen_dpi() / 96);
    let face: Vec<u16> = "Nirmala UI".encode_utf16().chain([0]).collect();
    // SAFETY: the face name is a live, nul-terminated string.
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            DEFAULT_QUALITY,
            0,
            PCWSTR(face.as_ptr()),
        )
    }
}

/// Stores a pointer-sized value in the window's user-data slot.
fn set_user_data(hwnd: HWND, value: usize) {
    // SAFETY: the window is live and the slot holds one pointer-sized value.
    #[cfg(target_pointer_width = "64")]
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, value as isize);
    }
    // SAFETY: as above; the 32-bit entry point takes an i32 slot.
    #[cfg(target_pointer_width = "32")]
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, value as i32);
    }
}

/// Reads back the pointer stored in the window's user-data slot.
fn user_data(hwnd: HWND) -> usize {
    // SAFETY: the window is live; a null window is never passed here.
    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    raw as isize as usize
}

/// The window class name, registered once per process.
fn class_name() -> PCWSTR {
    static NAME: OnceLock<Vec<u16>> = OnceLock::new();
    let name = NAME.get_or_init(|| CLASS_NAME.encode_utf16().chain([0]).collect());
    PCWSTR(name.as_ptr())
}

/// Registers the popup class once and answers whether it exists.
fn ensure_class() -> bool {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| {
        let instance = match unsafe { GetModuleHandleW(None) } {
            Ok(module) => HINSTANCE::from(module),
            Err(_) => return false,
        };
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: cursor,
            lpszClassName: class_name(),
            ..Default::default()
        };
        // SAFETY: the structure is fully initialized and lives for the call.
        unsafe { RegisterClassExW(&class) != 0 }
    })
}

/// Paints every row, highlighting the selected one.
unsafe fn paint(hwnd: HWND, data: &WindowData) {
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: the window is being painted inside WM_PAINT.
    let dc = unsafe { BeginPaint(hwnd, &mut paint) };
    if dc.is_invalid() {
        return;
    }
    let mut client = RECT::default();
    // SAFETY: the window is live and the rectangle is writable.
    let _ = unsafe { GetClientRect(hwnd, &mut client) };
    let background = unsafe { CreateSolidBrush(COLORREF(GetSysColor(COLOR_WINDOW))) };
    // SAFETY: the brush and the rectangle are live for the fill.
    unsafe { FillRect(dc, &client, background) };
    let _ = unsafe { DeleteObject(HGDIOBJ::from(background)) };

    let old = unsafe { SelectObject(dc, HGDIOBJ::from(data.font)) };
    unsafe { SetBkMode(dc, TRANSPARENT) };
    let row_height = data.row_height.max(1);
    for (index, item) in data.items.iter().enumerate() {
        let top = index as i32 * row_height;
        let row = RECT {
            left: 0,
            top,
            right: client.right,
            bottom: top + row_height,
        };
        if index == data.selected {
            let highlight = unsafe { CreateSolidBrush(COLORREF(GetSysColor(COLOR_HIGHLIGHT))) };
            unsafe { FillRect(dc, &row, highlight) };
            let _ = unsafe { DeleteObject(HGDIOBJ::from(highlight)) };
        }
        let text_top = top + (row_height - data.font_height) / 2;
        let padding = (row_height - data.font_height).max(0) / 2 + 4;

        // The serial is a quiet index in a smaller, muted font. It is drawn in
        // its own column and every row's text starts after it, so a wide Bangla
        // sign stack can never touch the number.
        let serial = (index + 1).to_string();
        let serial_wide: Vec<u16> = serial.encode_utf16().collect();
        let serial_color = if index == data.selected {
            COLOR_HIGHLIGHTTEXT
        } else {
            COLOR_GRAYTEXT
        };
        unsafe { SetTextColor(dc, COLORREF(GetSysColor(serial_color))) };
        let serial_old = unsafe { SelectObject(dc, HGDIOBJ::from(data.serial_font)) };
        let serial_top = top + (row_height - data.font_height) / 2 + (data.font_height / 6);
        let _ = unsafe { TextOutW(dc, padding, serial_top, &serial_wide) };
        unsafe { SelectObject(dc, serial_old) };

        let color = if index == data.selected {
            COLOR_HIGHLIGHTTEXT
        } else {
            COLOR_WINDOWTEXT
        };
        unsafe { SetTextColor(dc, COLORREF(GetSysColor(color))) };
        let wide: Vec<u16> = item.encode_utf16().collect();
        let _ = unsafe { TextOutW(dc, padding + data.serial_width, text_top, &wide) };
    }
    unsafe {
        SelectObject(dc, old);
        let _ = EndPaint(hwnd, &paint);
    }
}

/// The work area of the monitor the caret is on.
fn work_area(anchor: &RECT) -> RECT {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the anchor is a valid rectangle and the info is writable.
    let monitor = unsafe { MonitorFromRect(anchor, MONITOR_DEFAULTTONEAREST) };
    if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        info.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        }
    }
}

/// Moves the popup under the caret without activating it.
fn place_window(hwnd: HWND, data: &WindowData) {
    let (x, y) = place(&data.anchor, data.size, &work_area(&data.anchor));
    // SAFETY: the window is live and the size comes from the last measurement.
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            data.size.0,
            data.size.1,
            SWP_NOACTIVATE,
        )
    };
}

/// Re-probes the caret and repositions the popup.
unsafe fn follow_caret(hwnd: HWND, data: *mut WindowData) {
    // SAFETY: the caller passes the live data block the window was made with.
    let data = unsafe { &mut *data };
    if data.items.is_empty() {
        // A timer queued before the list was hidden must not resurrect an
        // empty popup: it would sit on top of the caret and do nothing.
        // SAFETY: the window is live and this is its owner thread.
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_REPOSITION);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        data.timer = false;
        return;
    }
    if let Some(anchor) = probe_anchor(&data.context.0, data.tid) {
        data.anchor = anchor;
        place_window(hwnd, data);
    }
    // SAFETY: the window is live.
    let _ = unsafe { InvalidateRect(Some(hwnd), None, true) };
}

/// The window procedure: paint, reposition, and report clicks.
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the slot holds either zero or the pointer stored at creation.
    let pointer = user_data(hwnd) as *const WindowData;
    match message {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            if !pointer.is_null() {
                // SAFETY: the pointer is live for the window's lifetime.
                unsafe { paint(hwnd, &*pointer) };
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if !pointer.is_null() {
                // SAFETY: as above.
                unsafe { follow_caret(hwnd, pointer.cast_mut()) };
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if !pointer.is_null() {
                // SAFETY: the pointer is the block set as this window's user
                // data and is only cleared on WM_NCDESTROY.
                let data = unsafe { &*pointer };
                // The popup is not per-monitor DPI aware, so the client
                // coordinates in lparam are its own.
                let y = ((lparam.0 >> 16) & 0xffff) as u16 as i16 as i32;
                let row = (y / data.row_height.max(1)) as usize;
                if row < data.items.len() {
                    super::service::click_candidate(&data.service, data.id, row);
                }
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            // The slot is cleared so a late message cannot dereference freed
            // data; the owner frees the block after DestroyWindow.
            set_user_data(hwnd, 0);
            LRESULT(0)
        }
        // SAFETY: every message not handled above belongs to the default procedure.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// The suggestion popup: a hidden window that is shown while typing.
pub(crate) struct SuggestionWindow {
    hwnd: usize,
    data: usize,
}

impl SuggestionWindow {
    /// A window that has not been created yet.
    pub(crate) fn new() -> Self {
        Self { hwnd: 0, data: 0 }
    }

    /// Creates the popup on first use; false when the class is unavailable.
    fn create(
        &mut self,
        service: &Arc<StdMutex<State>>,
        id: usize,
        context: &ITfContext,
        tid: u32,
    ) -> bool {
        if self.hwnd != 0 {
            return true;
        }
        if !ensure_class() {
            return false;
        }
        let data = Box::into_raw(Box::new(WindowData::new(context, tid, id, service)));
        let instance = unsafe { GetModuleHandleW(None) }.map(HINSTANCE::from).ok();
        // SAFETY: the class is registered and the data outlives the window.
        let Ok(hwnd) = (unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                class_name(),
                PCWSTR::null(),
                WS_POPUP | WS_BORDER,
                0,
                0,
                10,
                10,
                None,
                None,
                instance,
                Some(data.cast()),
            )
        }) else {
            // SAFETY: the allocation was made above and never handed out.
            unsafe { drop(Box::from_raw(data)) };
            return false;
        };
        // The window is live and the slot is free until now.
        set_user_data(hwnd, data as usize);
        self.hwnd = hwnd.0 as usize;
        self.data = data as usize;
        true
    }

    /// Shows the list under the anchor, painting it without activating.
    pub(crate) fn show(
        &mut self,
        service: &Arc<StdMutex<State>>,
        id: usize,
        items: &[String],
        anchor: RECT,
        context: &ITfContext,
        tid: u32,
    ) {
        if items.len() < 2 {
            self.hide();
            return;
        }
        if !self.create(service, id, context, tid) {
            return;
        }
        // SAFETY: the window and its data block are live and this is the owner
        // thread, so no other access can be in flight.
        let data = unsafe { &mut *(self.data as *mut WindowData) };
        data.items = items.to_vec();
        data.selected = 0;
        data.anchor = anchor;
        data.id = id;
        data.context = SendContext(context.clone());
        data.tid = tid;
        data.service = Arc::downgrade(service);
        data.measure();
        if data.size.1 <= 2 {
            self.hide();
            return;
        }
        let hwnd = HWND(self.hwnd as *mut std::ffi::c_void);
        place_window(hwnd, data);
        // SAFETY: the window is live; showing it without activation keeps the
        // keyboard focus in the host document.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        // SAFETY: as above.
        let _ = unsafe { InvalidateRect(Some(hwnd), None, true) };
        if !data.timer {
            // SAFETY: the popup is a real window on this thread.
            let set = unsafe { SetTimer(Some(hwnd), TIMER_REPOSITION, REPOSITION_MS, None) };
            data.timer = set != 0;
        }
    }

    /// Moves the highlight without touching the window text.
    pub(crate) fn set_selected(&mut self, selected: usize) {
        if self.data == 0 || self.hwnd == 0 {
            return;
        }
        // SAFETY: the data block belongs to the live window.
        let data = unsafe { &mut *(self.data as *mut WindowData) };
        data.selected = selected;
        // SAFETY: the window is live.
        let _ =
            unsafe { InvalidateRect(Some(HWND(self.hwnd as *mut std::ffi::c_void)), None, false) };
    }

    /// Hides the list and stops the timer.
    pub(crate) fn hide(&mut self) {
        if self.hwnd == 0 {
            return;
        }
        let hwnd = HWND(self.hwnd as *mut std::ffi::c_void);
        // SAFETY: the window is live.
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_REPOSITION);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        if self.data != 0 {
            // SAFETY: the data block is owned by this window.
            let data = unsafe { &mut *(self.data as *mut WindowData) };
            data.timer = false;
            data.items.clear();
        }
    }

    /// Destroys the window and frees its data.
    pub(crate) fn destroy(&mut self) {
        self.hide();
        if self.hwnd != 0 {
            // SAFETY: the window is live and this is its owner thread.
            let _ = unsafe { DestroyWindow(HWND(self.hwnd as *mut std::ffi::c_void)) };
            self.hwnd = 0;
        }
        if self.data != 0 {
            // SAFETY: the block was allocated by Box::into_raw and is owned here.
            unsafe { drop(Box::from_raw(self.data as *mut WindowData)) };
            self.data = 0;
        }
    }
}

impl Drop for SuggestionWindow {
    fn drop(&mut self) {
        self.destroy();
    }
}
