//! The candidate window: the suggestion card drawn beside the caret.
//!
//! This module is a host, not a renderer. The card's geometry, its Bengali
//! shaping, its colours, its page dots and its hit regions all come from
//! `avro-ui`, which names no platform; this file only asks for a bitmap and
//! blits it (`docs/DECISIONS.md` R-D38). The same `avro-ui` code paints the
//! Linux and macOS cards, so the three cannot drift apart.
//!
//! The window is one layered popup per text service, created on the apartment
//! thread that owns the TSF thread manager, and it is never activated: keys
//! keep going to the host, so the key sink owns selection and commit, and a
//! mouse click only reports what it hit. Its position comes from the host
//! itself, from `ITfContextView::GetTextExt` on the selection, probed again on
//! every keystroke and on a short timer, so the list follows the caret when the
//! document scrolls or the layout moves under it.
//!
//! Nothing here decides a word: the items are the strings the session's
//! suggestion already ranked.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr;
use std::sync::{Arc, Mutex as StdMutex, OnceLock, Weak};

use avro_ui::candidate_model::{CandidateViewModel, ThemeMode};
use avro_ui::renderer::{CandidateRenderer, HitTarget, RenderOptions, RenderedPopup};

use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MapWindowPoints, MonitorFromPoint, ReleaseDC,
    SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::TextServices::{
    ITfContext, ITfEditSession, ITfEditSession_Impl, TF_CONTEXT_EDIT_CONTEXT_FLAGS, TF_ES_READ,
    TF_ES_SYNC, TF_SELECTION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, IDC_ARROW,
    IsWindowVisible, KillTimer, LoadCursorW, MA_NOACTIVATE, RegisterClassExW, SW_HIDE,
    SW_SHOWNOACTIVATE, SetTimer, SetWindowLongPtrW, ShowWindow, ULW_ALPHA, UpdateLayeredWindow,
    WM_LBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY, WM_TIMER,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, Result, implement, w};

use super::service::State;

/// Identifies the reposition timer inside the popup window.
const TIMER_REPOSITION: usize = 1;
/// How often the anchor is re-probed while the list is up, in milliseconds.
const REPOSITION_MS: u32 = 200;
/// The gap between the caret's line and the card, in logical pixels.
const CARD_GAP: f32 = 4.0;
/// One wheel notch, the unit `WM_MOUSEWHEEL` counts in.
const WHEEL_DELTA: i32 = 120;
/// The window class the popup registers.
const CLASS_NAME: &str = "AvroTsfCandidates";
/// A page of words the warm-up card is built from. They are common Bengali
/// words, so the fonts and the glyphs a first suggestion needs are the ones
/// the warm-up has already shaped.
const SAMPLE_WORDS: &[&str] = &["আমি", "আমার", "আমরা", "আমাদের", "আমাকে", "আমারই"];

/// The theme Windows is set to, or `None` when the machine never chose one.
fn system_light_apps() -> Option<bool> {
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let mut value = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: the key and value names are literals and the buffer is sized.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    status.is_ok().then_some(value != 0)
}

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

/// Where the window goes so its visible card sits under the caret and inside
/// the work area.
///
/// `card` is the visible card's size in physical pixels and `inset` is the
/// transparent margin the bitmap carries, so the card's own corner — not the
/// bitmap's — is what is placed; `avro-ui` sends a zero inset today, because
/// the card fills its bitmap. The card flips above the caret when
/// there is no room below it, and slides left when it would leave the work
/// area; both are re-checked on every paint, because the card's width changes
/// with the words it shows.
#[must_use]
pub(crate) fn place(
    anchor: &RECT,
    card: (i32, i32),
    inset: (i32, i32),
    gap: i32,
    work: &RECT,
) -> (i32, i32) {
    let mut x = anchor.left;
    let mut y = anchor.bottom + gap;
    if x + card.0 > work.right {
        x = work.right - card.0;
    }
    if x < work.left {
        x = work.left;
    }
    if y + card.1 > work.bottom {
        // No room below the caret: sit above the line instead.
        y = anchor.top - gap - card.1;
    }
    if y < work.top {
        y = work.top;
    }
    (x - inset.0, y - inset.1)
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
            unsafe { ManuallyDrop::drop(&mut selection[0].range) }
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
    use windows::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GetGUIThreadInfo};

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

/// The work area of the monitor the caret is on.
fn work_area(anchor: &RECT) -> RECT {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let point = POINT {
        x: anchor.left,
        y: anchor.bottom,
    };
    // SAFETY: the point is a value and the info structure is writable.
    let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) };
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

/// A cached top-down 32-bit `DIB` section and the memory DC that selects it.
///
/// The card's size changes with the words it shows, so the surface is rebuilt
/// whenever the bitmap's size changes and kept otherwise: a keystroke that does
/// not widen the card reuses the same pixels.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Surface {
    /// A surface of `width` by `height` physical pixels, or `None` when the
    /// system refuses the allocation.
    fn new(width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        // SAFETY: a screen DC is valid for the lifetime of the query.
        let screen = unsafe { GetDC(None) };
        // SAFETY: the screen DC is live; the memory DC is released in `drop`.
        let dc = unsafe { CreateCompatibleDC(Some(screen)) };
        // SAFETY: the DC was taken above and is released here.
        unsafe { ReleaseDC(None, screen) };
        if dc.is_invalid() {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // A negative height makes the rows run top-down, which is the
                // order the renderer writes them in.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                // BI_RGB: uncompressed, so the bits are the pixels.
                biCompression: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = ptr::null_mut();
        // SAFETY: the info structure is fully initialized and the out pointer
        // is writable.
        let bitmap =
            unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) };
        let Ok(bitmap) = bitmap else {
            // SAFETY: the DC was created above and is owned here.
            unsafe {
                let _ = DeleteDC(dc);
            }
            return None;
        };
        if bits.is_null() {
            // SAFETY: both handles were created above and are owned here.
            unsafe {
                let _ = DeleteObject(HGDIOBJ::from(bitmap));
                let _ = DeleteDC(dc);
            }
            return None;
        }
        // SAFETY: the DC is live and the bitmap belongs to it from here.
        let previous = unsafe { SelectObject(dc, HGDIOBJ::from(bitmap)) };
        Some(Self {
            dc,
            bitmap,
            previous,
            bits: bits.cast::<u8>(),
            width,
            height,
        })
    }

    /// Copies premultiplied BGRA pixels into the section.
    fn upload(&mut self, bgra: &[u8]) {
        let length = (self.width as usize * self.height as usize * 4).min(bgra.len());
        // SAFETY: the section owns `width * height * 4` bytes and `length`
        // never exceeds that or the source.
        unsafe { ptr::copy_nonoverlapping(bgra.as_ptr(), self.bits, length) };
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: the handles were created by this struct and are released
        // once, after the bitmap is deselected.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(HGDIOBJ::from(self.bitmap));
            let _ = DeleteDC(self.dc);
        }
    }
}

/// The data the popup window paints and the mouse handler commits with.
struct WindowData {
    view: CandidateViewModel,
    renderer: CandidateRenderer,
    /// The theme the user picked, which wins over the system's setting.
    theme_override: Option<ThemeMode>,
    anchor: RECT,
    /// The context a click commits into. A window built ahead of the first
    /// session has none yet, and `show` fills it in.
    context: Option<SendContext>,
    tid: u32,
    id: usize,
    service: Weak<StdMutex<State>>,
    timer: bool,
    tracking: bool,
    /// The wheel movement not yet worth a page.
    wheel: i32,
    surface: Option<Surface>,
    /// The last painted card, which is what a click is hit-tested against.
    popup: RenderedPopup,
    /// The scale the last paint used, so the gap and the clamp match it.
    scale: f32,
}

impl WindowData {
    fn new(tid: u32, id: usize, service: &Arc<StdMutex<State>>) -> Self {
        Self {
            view: CandidateViewModel::new(),
            renderer: CandidateRenderer::new(),
            theme_override: None,
            anchor: RECT::default(),
            context: None,
            tid,
            id,
            service: Arc::downgrade(service),
            timer: false,
            tracking: false,
            wheel: 0,
            surface: None,
            popup: RenderedPopup::default(),
            scale: 1.0,
        }
    }

    /// The scale of the monitor the popup is on, where `1.0` is 96 DPI.
    fn scale(&self, hwnd: HWND) -> f32 {
        // SAFETY: the window is live; a null window answers 0, which is
        // treated as the design's own scale.
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
    }

    /// Paints the card and blits it onto the layered window.
    fn paint(&mut self, hwnd: HWND) {
        if self.view.is_empty() {
            return;
        }
        let scale = self.scale(hwnd);
        self.scale = scale;
        let theme = ThemeMode::resolve(system_light_apps(), self.theme_override);
        let options = RenderOptions::new(theme).with_scale(scale);
        self.popup = self.renderer.render(&self.view, options);

        let width = self.popup.width_px as i32;
        let height = self.popup.height_px as i32;
        let rebuild = self
            .surface
            .as_ref()
            .is_none_or(|surface| surface.width != width || surface.height != height);
        if rebuild {
            self.surface = Surface::new(width, height);
        }
        let Some(surface) = self.surface.as_mut() else {
            return;
        };
        surface.upload(&self.popup.to_premultiplied_bgra());

        let card = (
            self.popup.logical_card_size.0.round() as i32,
            self.popup.logical_card_size.1.round() as i32,
        );
        let gap = (CARD_GAP * scale).round() as i32;
        let (x, y) = place(
            &self.anchor,
            card,
            self.popup.card_inset_px,
            gap,
            &work_area(&self.anchor),
        );
        let destination = POINT { x, y };
        let size = SIZE {
            cx: width,
            cy: height,
        };
        let source = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: 0, // AC_SRC_OVER
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            // AC_SRC_ALPHA: the bitmap's own alpha channel is the shape.
            AlphaFormat: 1,
        };
        // SAFETY: the window is live, the surface owns the pixels for the call
        // and every structure outlives it.
        let _ = unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(ptr::from_ref(&destination)),
                Some(ptr::from_ref(&size)),
                Some(surface.dc),
                Some(ptr::from_ref(&source)),
                COLORREF(0),
                Some(ptr::from_ref(&blend)),
                ULW_ALPHA,
            )
        };
    }

    /// The row under a point in the bitmap, if the point is on one.
    fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        match self.popup.hit_test(x, y)? {
            HitTarget::Row(row) => Some(row),
            HitTarget::PageDot(_) => None,
        }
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

/// Re-probes the caret and repaints.
unsafe fn follow_caret(hwnd: HWND, data: *mut WindowData) {
    // SAFETY: the caller passes the live data block the window was made with.
    let data = unsafe { &mut *data };
    // A timer queued before the list was hidden must not resurrect an empty
    // popup, and a window warmed up at activation has no context to ask yet.
    if data.view.is_empty() || data.context.is_none() {
        // SAFETY: the window is live and this is its owner thread.
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_REPOSITION);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        data.timer = false;
        return;
    }
    let Some(context) = data.context.as_ref() else {
        return;
    };
    if let Some(anchor) = probe_anchor(&context.0, data.tid) {
        data.anchor = anchor;
    }
    data.paint(hwnd);
    // A host that paints over its own client area, or another topmost window,
    // must not cost the user the list: the timer is the one place that knows
    // the card is still meant to be on screen.
    // SAFETY: the window is live and this is its owner thread.
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        // SAFETY: as above; showing without activation keeps the caret in the
        // host document.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
    }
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
        // A click on the card must never take the focus from the document.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_TIMER => {
            if !pointer.is_null() {
                // SAFETY: as above.
                unsafe { follow_caret(hwnd, pointer.cast_mut()) }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !pointer.is_null() {
                // SAFETY: the pointer is the block set as this window's user
                // data and is only cleared on WM_NCDESTROY.
                let data = unsafe { &mut *pointer.cast_mut() };
                if !data.tracking {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    // SAFETY: the structure is writable and names this window.
                    data.tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
                }
                let x = (lparam.0 & 0xffff) as u16 as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xffff) as u16 as i16 as i32;
                let row = data.row_at(x, y);
                if data.view.set_hovered(row) {
                    data.paint(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if !pointer.is_null() {
                // SAFETY: as above.
                let data = unsafe { &mut *pointer.cast_mut() };
                data.tracking = false;
                if data.view.set_hovered(None) {
                    data.paint(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if !pointer.is_null() {
                // SAFETY: as above. The borrow ends before the service is
                // called: that path repaints through this same block.
                let (moved, index) = {
                    let data = unsafe { &mut *pointer.cast_mut() };
                    let delta = ((wparam.0 >> 16) & 0xffff) as u16 as i16 as i32;
                    data.wheel += delta;
                    if data.wheel.abs() < WHEEL_DELTA {
                        (None, None)
                    } else {
                        let notches = data.wheel / WHEEL_DELTA;
                        data.wheel -= notches * WHEEL_DELTA;
                        data.view.on_wheel(notches * WHEEL_DELTA);
                        let moved = Some((data.service.clone(), data.id));
                        (moved, data.view.selected_global_index())
                    }
                };
                // The engine's highlight follows the page the wheel showed,
                // so the next arrow key steps from the row the user sees
                // instead of from the row on the page they left.
                if let (Some((service, id)), Some(index)) = (moved, index) {
                    if !super::service::select_candidate(&service, id, index) {
                        // SAFETY: as above.
                        let data = unsafe { &mut *pointer.cast_mut() };
                        data.paint(hwnd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if !pointer.is_null() {
                // SAFETY: as above.
                let data = unsafe { &mut *pointer.cast_mut() };
                let x = (lparam.0 & 0xffff) as u16 as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xffff) as u16 as i16 as i32;
                match data.popup.hit_test(x, y) {
                    Some(HitTarget::PageDot(page)) => {
                        data.view.go_to_page(page);
                        // A dot jumps the card to its page, and the engine's
                        // highlight follows it: an arrow key then steps from
                        // the page the user is looking at.
                        let (id, service, index) = (
                            data.id,
                            data.service.clone(),
                            data.view.selected_global_index(),
                        );
                        if let Some(index) = index {
                            if !super::service::select_candidate(&service, id, index) {
                                // SAFETY: as above.
                                let data = unsafe { &mut *pointer.cast_mut() };
                                data.paint(hwnd);
                            }
                        }
                    }
                    Some(HitTarget::Row(row)) => {
                        if let Some(index) = data.view.global_for_slot(row) {
                            super::service::click_candidate(&data.service, data.id, index);
                        }
                    }
                    None => {}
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

/// What one refresh asks the popup to show.
///
/// The fields are the whole of a refresh: the list, the row it highlights, the
/// caret it sits under and the context a click would commit into.
pub(crate) struct ShowRequest<'a> {
    pub(crate) service: &'a Arc<StdMutex<State>>,
    pub(crate) id: usize,
    pub(crate) items: &'a [String],
    pub(crate) active: usize,
    pub(crate) anchor: RECT,
    pub(crate) context: &'a ITfContext,
    pub(crate) tid: u32,
}

/// The suggestion popup: a hidden layered window that is shown while typing.
pub(crate) struct SuggestionWindow {
    hwnd: usize,
    data: usize,
}

impl SuggestionWindow {
    /// A window that has not been created yet.
    pub(crate) fn new() -> Self {
        Self { hwnd: 0, data: 0 }
    }

    /// The live window handle, if the window exists.
    fn handle(&self) -> Option<HWND> {
        (self.hwnd != 0).then_some(HWND(self.hwnd as *mut c_void))
    }

    /// The live data block, if the window exists.
    fn block(&self) -> Option<&WindowData> {
        (self.data != 0).then(|| unsafe { &*(self.data as *const WindowData) })
    }

    /// The live data block, mutably. The popup is only ever touched on the
    /// apartment thread that created it, so no other access can be in flight.
    fn block_mut(&mut self) -> Option<&mut WindowData> {
        (self.data != 0).then(|| unsafe { &mut *(self.data as *mut WindowData) })
    }

    /// Creates the popup on first use; false when the class is unavailable.
    fn create(&mut self, service: &Arc<StdMutex<State>>, id: usize, tid: u32) -> bool {
        if self.hwnd != 0 {
            return true;
        }
        if !ensure_class() {
            return false;
        }
        let data = Box::into_raw(Box::new(WindowData::new(tid, id, service)));
        let instance = unsafe { GetModuleHandleW(None) }.map(HINSTANCE::from).ok();
        // SAFETY: the class is registered and the data outlives the window.
        let Ok(hwnd) = (unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                class_name(),
                PCWSTR::null(),
                // No border: the card paints its own hairline and its own
                // rounded corners into the bitmap.
                WS_POPUP,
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

    /// Builds the window, reads the system's fonts and paints one card into
    /// the bitmap while the service activates, so the first suggestion of a
    /// session does not pay for any of it.
    ///
    /// The work is the same work a real suggestion does: the font system and
    /// its glyph cache are loaded, Bengali is shaped, the `DIB` section is
    /// allocated and one bitmap is blended, all on the apartment thread that
    /// will later paint the real card. The window stays hidden, so nothing
    /// appears and no key is affected.
    pub(crate) fn prewarm(&mut self, service: &Arc<StdMutex<State>>, tid: u32) {
        if self.hwnd != 0 || !self.create(service, 0, tid) {
            return;
        }
        let Some(hwnd) = self.handle() else {
            return;
        };
        let Some(data) = self.block_mut() else {
            return;
        };
        let sample: Vec<String> = SAMPLE_WORDS.iter().map(|word| (*word).to_owned()).collect();
        data.view.set_items(sample, 0);
        data.paint(hwnd);
        data.view.clear();
        data.popup = RenderedPopup::default();
    }

    /// Shows the list under the anchor, painting it without activating.
    pub(crate) fn show(&mut self, request: ShowRequest<'_>) {
        if request.items.len() < 2 {
            self.hide();
            return;
        }
        if !self.create(request.service, request.id, request.tid) {
            return;
        }
        let Some(hwnd) = self.handle() else {
            return;
        };
        // SAFETY: the window and its data block are live and this is the owner
        // thread, so no other access can be in flight.
        let Some(data) = self.block_mut() else {
            return;
        };
        data.view.set_items(request.items.to_vec(), request.active);
        data.anchor = request.anchor;
        data.id = request.id;
        data.context = Some(SendContext(request.context.clone()));
        data.tid = request.tid;
        data.service = Arc::downgrade(request.service);
        data.paint(hwnd);
        // SAFETY: the window is live; showing it without activation keeps the
        // keyboard focus in the host document.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        if !data.timer {
            // SAFETY: the popup is a real window on this thread.
            let set = unsafe { SetTimer(Some(hwnd), TIMER_REPOSITION, REPOSITION_MS, None) };
            data.timer = set != 0;
        }
    }

    /// Moves the highlight to one row of the whole list and repaints.
    pub(crate) fn set_selected(&mut self, selected: usize) {
        let Some(hwnd) = self.handle() else {
            return;
        };
        let Some(data) = self.block_mut() else {
            return;
        };
        data.view.select_global(selected);
        data.paint(hwnd);
    }

    /// Flips `delta` pages and answers the row the new page highlights, so the
    /// engine's selection follows the page the user is reading.
    ///
    /// The caller repaints through [`Self::set_selected`], which is the same
    /// path an arrow key takes: the page and the highlight are one state, and
    /// painting them twice would only cost a frame.
    pub(crate) fn page(&mut self, delta: isize) -> Option<usize> {
        let data = self.block_mut()?;
        if delta > 0 {
            data.view.next_page();
        } else if delta < 0 {
            data.view.prev_page();
        }
        data.view.selected_global_index()
    }

    /// The position in the whole list of the row at `slot` on the page being
    /// shown, which is what a number-row key names.
    pub(crate) fn global_for_slot(&self, slot: usize) -> Option<usize> {
        self.block()?.view.global_for_slot(slot)
    }

    /// The caret rectangle the list is anchored to, while it is showing a
    /// list. A caller whose probe failed keeps the list where it is.
    pub(crate) fn anchor(&self) -> Option<RECT> {
        let data = self.block()?;
        (!data.view.is_empty() && data.context.is_some()).then_some(data.anchor)
    }

    /// Hides the list only when it belongs to the context `id`.
    ///
    /// A host with several contexts raises `OnPopContext` and
    /// `OnCompositionTerminated` for contexts the user is not typing in; those
    /// must not take the card away from the one that is.
    pub(crate) fn hide_for(&mut self, id: usize) {
        if self.block().is_some_and(|data| data.id == id) {
            self.hide();
        }
    }

    /// Hides the list and stops the timer.
    pub(crate) fn hide(&mut self) {
        let Some(hwnd) = self.handle() else {
            return;
        };
        // SAFETY: the window is live.
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_REPOSITION);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        if let Some(data) = self.block_mut() {
            data.timer = false;
            data.tracking = false;
            data.wheel = 0;
            data.view.clear();
            data.popup = RenderedPopup::default();
        }
    }

    /// Destroys the window and frees its data.
    pub(crate) fn destroy(&mut self) {
        self.hide();
        if let Some(hwnd) = self.handle() {
            // SAFETY: the window is live and this is its owner thread.
            let _ = unsafe { DestroyWindow(hwnd) };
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
