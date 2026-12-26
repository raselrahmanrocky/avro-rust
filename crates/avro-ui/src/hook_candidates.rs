//! The layered candidate popup the low-level hook backend shows.
//!
//! The hook crate owns the key translation and decides what is listed, what is
//! selected and what a commit writes. It cannot draw a window without linking
//! `avro-ui`, so the shell installs this host through
//! [`avro_hook::windows::set_candidate_host`]. The card is painted by the same
//! [`CandidateRenderer`] and [`CandidateViewModel`] the TSF popup uses, so both
//! backends look and page identically.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr;
use std::sync::Arc;
use std::time::Duration;

use crate::candidate_model::{CandidateViewModel, ThemeMode, ThemePreference};
use crate::event_bridge::{UiEvent, UiSender};
use crate::renderer::{CandidateRenderer, HitTarget, RenderOptions, RenderedPopup};
use crate::window_style::apply_floating_window_styles;
use avro_hook::candidates::CardTheme;
use avro_hook::windows::{self as hook_windows, CandidateCard, CandidateHost, ScreenRect};

use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, ClientToScreen, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, HBITMAP, HDC,
    HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromWindow, ReleaseDC,
    SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetCursorPos,
    GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, HC_ACTION, HHOOK, IDC_ARROW,
    IsWindowVisible, KillTimer, LoadCursorW, MA_NOACTIVATE, MSG, PM_REMOVE, RegisterClassExW,
    SW_HIDE, SW_SHOWNOACTIVATE, SetTimer, SetWindowLongPtrW, SetWindowsHookExW, ShowWindow,
    ULW_ALPHA, UnhookWindowsHookEx, UpdateLayeredWindow, WH_GETMESSAGE, WM_LBUTTONDOWN,
    WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY, WM_NCLBUTTONDOWN,
    WM_NCRBUTTONDOWN, WM_NULL, WM_RBUTTONDOWN, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

/// Identifies the reposition timer inside the popup window.
const TIMER_REPOSITION: usize = 1;
/// How often the anchor is re-probed while the list is up, in milliseconds.
const REPOSITION_MS: u32 = 200;
/// The gap between the caret's line and the card, in logical pixels.
const CARD_GAP: f32 = 4.0;
/// The room a card leaves at each edge of the monitor's work area.
const WORK_AREA_MARGIN_PX: u32 = 12;
/// The widest the candidate card may grow, in logical pixels.
///
/// The work-area limit alone lets a long compound word allocate a bitmap as
/// wide as a 4K monitor. Four hundred eighty logical pixels fits the card's
/// longest useful word and keeps the per-paint DIB at roughly 480 × 190 × 4
/// bytes at 100% scale even on a wide display.
const MAX_CARD_LOGICAL_WIDTH: f32 = 480.0;
/// The window class the hook popup registers.
const CLASS_NAME: &str = "AvroHookCandidates";
/// The message Windows broadcasts after the personalisation settings change.
const WM_SETTINGCHANGE: u32 = 0x001A;
/// The area name that broadcast carries when the light/dark choice changed.
const IMMERSIVE_COLOR_SET: &str = "ImmersiveColorSet";

/// The popup whose card is on screen, and the data a click needs.
#[derive(Clone, Copy)]
struct CardTarget {
    data: usize,
    hwnd: usize,
}

thread_local! {
    static CARD_TARGET: Cell<Option<CardTarget>> = const { Cell::new(None) };
    /// The popup is created lazily on the UI thread and lives only there.
    static POPUP: RefCell<Popup> = const { RefCell::new(Popup { hwnd: 0, data: 0 }) };
    /// Cancels a pending popup-shell release when the next word starts.
    static RELEASE_GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// How long the empty popup shell (native window + font/shaper runtime) is kept
/// between words before it is destroyed.
///
/// Hiding a card already releases the heavy parts immediately: the DIB
/// surface, the software pixmap, the rendered pixels, the glyph cache and the
/// view items. Keeping only the empty window and the font database for a short
/// grace avoids rebuilding them on every word during continuous typing, which
/// fragmented the heap and left more committed memory behind. Once the user
/// pauses for this long, the shell is destroyed and the working set trimmed.
const RELEASE_AFTER_HIDE: Duration = Duration::from_millis(1500);

fn wheel_delta(wparam: usize) -> i32 {
    i32::from(((wparam >> 16) & 0xffff) as u16 as i16)
}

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

fn max_card_width(work: &RECT, scale: f32) -> Option<u32> {
    // The monitor is the outer bound; MAX_CARD_LOGICAL_WIDTH is the bitmap
    // budget. `max_width_px` is in physical pixels, so the logical budget is
    // scaled here before the renderer computes its tightly fitted bitmap.
    let budget = (MAX_CARD_LOGICAL_WIDTH * scale).round().max(1.0) as u32;
    u32::try_from(work.right - work.left)
        .ok()
        .map(|width| width.saturating_sub(WORK_AREA_MARGIN_PX))
        .map(|width| width.min(budget))
        .filter(|width| *width > 0)
}

/// Answers whether a `WM_SETTINGCHANGE` broadcast says the light/dark choice
/// changed.
///
/// # Safety
///
/// `lparam` must be either zero or a NUL-terminated wide string that stays
/// alive for the call.
unsafe fn is_immersive_color_change(lparam: LPARAM) -> bool {
    let pointer = lparam.0 as *const u16;
    if pointer.is_null() {
        return false;
    }
    let mut length = 0usize;
    while length < IMMERSIVE_COLOR_SET.len() + 1 {
        // SAFETY: the caller guarantees a NUL-terminated string.
        if unsafe { *pointer.add(length) } == 0 {
            break;
        }
        length += 1;
    }
    // SAFETY: `length` counts a valid prefix of the caller's string.
    let area = unsafe { std::slice::from_raw_parts(pointer, length) };
    area == IMMERSIVE_COLOR_SET.encode_utf16().collect::<Vec<u16>>()
}

fn place(anchor: &RECT, card: (i32, i32), inset: (i32, i32), gap: i32, work: &RECT) -> (i32, i32) {
    let mut x = anchor.left;
    let mut y = anchor.bottom + gap;
    if y + card.1 > work.bottom {
        y = anchor.top - gap - card.1;
    }
    if work.right > work.left && work.bottom > work.top {
        let max_x = work.right - card.0;
        let max_y = work.bottom - card.1;
        x = if max_x >= work.left {
            x.clamp(work.left, max_x)
        } else {
            work.left
        };
        y = if max_y >= work.top {
            y.clamp(work.top, max_y)
        } else {
            work.top
        };
    }
    (x - inset.0, y - inset.1)
}

/// The work area of the monitor `window` is on, falling back to the monitor
/// nearest `anchor` when there is no window.
fn work_area(window: HWND, anchor: &RECT) -> RECT {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: handles and points are values and the info structure is writable.
    let monitor = if !window.0.is_null() {
        unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) }
    } else {
        let point = POINT {
            x: anchor.left,
            y: anchor.bottom,
        };
        unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) }
    };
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

struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Surface {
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
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = ptr::null_mut();
        // SAFETY: the info structure is initialized and the out pointer is writable.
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

    fn upload_rgba(&mut self, rgba: &[u8]) {
        let pixels = (self.width as usize * self.height as usize).min(rgba.len() / 4);
        // SAFETY: the section owns `width * height * 4` bytes and `pixels`
        // never exceeds that or the source.
        let destination = unsafe { std::slice::from_raw_parts_mut(self.bits, pixels * 4) };
        for (pixel, source) in destination
            .chunks_exact_mut(4)
            .zip(rgba.chunks_exact(4).take(pixels))
        {
            pixel[0] = source[2];
            pixel[1] = source[1];
            pixel[2] = source[0];
            pixel[3] = source[3];
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: the handles were created by this struct and released once.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(HGDIOBJ::from(self.bitmap));
            let _ = DeleteDC(self.dc);
        }
    }
}

struct WindowData {
    view: CandidateViewModel,
    renderer: CandidateRenderer,
    theme: ThemePreference,
    painted_theme: ThemeMode,
    anchor: RECT,
    /// The foreground window that owned the caret when the card was shown.
    owner_hwnd: isize,
    timer: bool,
    tracking: bool,
    hook: Option<HHOOK>,
    wheel: i32,
    surface: Option<Surface>,
    popup: RenderedPopup,
    scale: f32,
    painted_available: Option<u32>,
    placed: Option<(i32, i32)>,
}

impl WindowData {
    fn new() -> Self {
        Self {
            view: CandidateViewModel::new(),
            renderer: CandidateRenderer::new(),
            theme: ThemePreference::Auto,
            painted_theme: ThemeMode::Light,
            anchor: RECT::default(),
            owner_hwnd: 0,
            timer: false,
            tracking: false,
            hook: None,
            wheel: 0,
            surface: None,
            popup: RenderedPopup::default(),
            scale: 1.0,
            painted_available: None,
            placed: None,
        }
    }

    /// The foreground or popup window that decides the card's monitor.
    fn owner_handle(&self, hwnd: HWND) -> HWND {
        if self.owner_hwnd != 0 {
            HWND(self.owner_hwnd as *mut c_void)
        } else {
            hwnd
        }
    }

    fn scale(&self, hwnd: HWND) -> f32 {
        let target = self.owner_handle(hwnd);
        // SAFETY: the target is live; zero falls back to this popup's DPI.
        let mut dpi = unsafe { GetDpiForWindow(target) };
        if dpi == 0 && target != hwnd {
            // SAFETY: as above.
            dpi = unsafe { GetDpiForWindow(hwnd) };
        }
        if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
    }

    fn target_work_area(&self, hwnd: HWND) -> RECT {
        work_area(self.owner_handle(hwnd), &self.anchor)
    }

    fn paint(&mut self, hwnd: HWND) {
        if self.view.is_empty() {
            return;
        }
        let scale = self.scale(hwnd);
        self.scale = scale;
        let theme = self.theme.resolve(system_light_apps());
        self.painted_theme = theme;
        let work = self.target_work_area(hwnd);
        let available = max_card_width(&work, scale);
        self.painted_available = available;
        let options = RenderOptions::new(theme)
            .with_scale(scale)
            .with_max_width(available);
        self.renderer
            .render_into(&self.view, options, &mut self.popup);

        let width = self.popup.width_px as i32;
        let height = self.popup.height_px as i32;
        let rebuild = self
            .surface
            .as_ref()
            .is_none_or(|surface| surface.width != width || surface.height != height);
        if rebuild {
            self.surface = Surface::new(width, height);
            self.placed = None;
        }
        let Some(surface) = self.surface.as_mut() else {
            return;
        };
        surface.upload_rgba(&self.popup.pixels_rgba);
        self.blit(hwnd);
    }

    fn blit(&mut self, hwnd: HWND) {
        let Some(surface) = self.surface.as_ref() else {
            return;
        };
        let work = self.target_work_area(hwnd);
        let card = (surface.width, surface.height);
        let gap = (CARD_GAP * self.scale).round() as i32;
        let (x, y) = place(&self.anchor, card, self.popup.card_inset_px, gap, &work);
        let destination = POINT { x, y };
        let size = SIZE {
            cx: surface.width,
            cy: surface.height,
        };
        let source = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: 0,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: 1,
        };
        // SAFETY: the window is live and the surface outlives the call.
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
        self.placed = Some((x, y));
    }

    fn reposition(&mut self, hwnd: HWND) {
        let Some(surface) = self.surface.as_ref() else {
            return;
        };
        let card = (surface.width, surface.height);
        let work = self.target_work_area(hwnd);
        let gap = (CARD_GAP * self.scale).round() as i32;
        let (x, y) = place(&self.anchor, card, self.popup.card_inset_px, gap, &work);
        if self.placed != Some((x, y)) {
            self.blit(hwnd);
        }
    }

    fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        match self.popup.hit_test(x, y)? {
            HitTarget::Row(row) => Some(row),
            HitTarget::PageDot(_) => None,
        }
    }
}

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

fn user_data(hwnd: HWND) -> usize {
    // SAFETY: the window is live; a null window is never passed here.
    let raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    raw as isize as usize
}

fn class_name() -> PCWSTR {
    static NAME: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    let name = NAME.get_or_init(|| CLASS_NAME.encode_utf16().chain([0]).collect());
    PCWSTR(name.as_ptr())
}

fn ensure_class() -> bool {
    static REGISTERED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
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
        // SAFETY: the structure is initialized and lives for the call.
        unsafe { RegisterClassExW(&class) != 0 }
    })
}

fn install_message_hook(data: &mut WindowData, hwnd: HWND) {
    if data.hook.is_some() {
        return;
    }
    // SAFETY: the call takes no arguments and cannot fail.
    let thread = unsafe { GetCurrentThreadId() };
    // SAFETY: a null module handle asks for this process's own module.
    let module = unsafe { GetModuleHandleW(None) }.map(HINSTANCE::from).ok();
    // SAFETY: the procedure lives in this module and the hook is confined to
    // the thread that owns the popup and pumps its messages.
    let Ok(hook) =
        (unsafe { SetWindowsHookExW(WH_GETMESSAGE, Some(message_hook), module, thread) })
    else {
        return;
    };
    let target = CardTarget {
        data: data as *mut WindowData as usize,
        hwnd: hwnd.0 as usize,
    };
    CARD_TARGET.with(|slot| slot.set(Some(target)));
    data.hook = Some(hook);
}

fn remove_message_hook(data: &mut WindowData) {
    let Some(hook) = data.hook.take() else {
        return;
    };
    let ours = data as *mut WindowData as usize;
    CARD_TARGET.with(|slot| {
        if slot.get().is_some_and(|current| current.data == ours) {
            slot.set(None);
        }
    });
    // SAFETY: the handle came from the successful install above and is removed
    // once, on the thread that installed it.
    unsafe {
        let _ = UnhookWindowsHookEx(hook);
    }
}

unsafe extern "system" fn message_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let mut dismissed = false;
    if code == HC_ACTION as i32 && took_from_queue(wparam.0) {
        let message = lparam.0 as *mut MSG;
        if !message.is_null() {
            // SAFETY: a `WH_GETMESSAGE` hook is handed the live MSG the thread
            // is about to dispatch, and may edit it.
            let message = unsafe { &mut *message };
            if message.message == WM_MOUSEWHEEL && take_wheel(message) {
                message.message = WM_NULL;
            } else if click_outside_card(message) {
                dismissed = true;
            }
        }
    }
    if dismissed {
        hook_windows::candidate_host_dismissed();
    }
    // SAFETY: the arguments are the ones this hook was called with.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn is_click(message: u32) -> bool {
    matches!(
        message,
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN
    )
}

fn click_is_screen_coords(message: u32) -> bool {
    matches!(message, WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN)
}

fn click_point(lparam: isize) -> (i32, i32) {
    let x = (lparam & 0xffff) as u16 as i16 as i32;
    let y = ((lparam >> 16) & 0xffff) as u16 as i16 as i32;
    (x, y)
}

fn point_outside(point: (i32, i32), rect: &RECT) -> bool {
    point.0 < rect.left || point.0 >= rect.right || point.1 < rect.top || point.1 >= rect.bottom
}

fn click_outside_card(message: &MSG) -> bool {
    if !is_click(message.message) {
        return false;
    }
    let Some(target) = CARD_TARGET.with(Cell::get) else {
        return false;
    };
    let hwnd = HWND(target.hwnd as *mut c_void);
    if hwnd.0.is_null() {
        return false;
    }
    let mut rect = RECT::default();
    // SAFETY: the window is live while its hook is installed.
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return false;
    }
    let point = click_point(message.lParam.0);
    let point = if click_is_screen_coords(message.message) {
        point
    } else {
        let mut client = POINT {
            x: point.0,
            y: point.1,
        };
        // SAFETY: the window is live and the point is writable.
        if !unsafe { ClientToScreen(message.hwnd, &mut client) }.as_bool() {
            return false;
        }
        (client.x, client.y)
    };
    point_outside(point, &rect)
}

fn took_from_queue(wparam: usize) -> bool {
    wparam as u32 & PM_REMOVE.0 != 0
}

fn take_wheel(message: &MSG) -> bool {
    let Some(target) = CARD_TARGET.with(Cell::get) else {
        return false;
    };
    let hwnd = HWND(target.hwnd as *mut c_void);
    if hwnd.0.is_null() {
        return false;
    }
    let mut rect = RECT::default();
    // SAFETY: the window is live while its hook is installed.
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return false;
    }
    let mut point = message.pt;
    if point.x == 0 && point.y == 0 {
        // SAFETY: the out pointer names a live POINT.
        if unsafe { GetCursorPos(&mut point) }.is_err() {
            return false;
        }
    }
    if point.x < rect.left || point.x >= rect.right || point.y < rect.top || point.y >= rect.bottom
    {
        return false;
    }
    let selected = {
        // SAFETY: the pointer is the data block of the popup that installed the
        // hook; the hook runs on that popup's thread while its card is visible.
        let data = unsafe { &mut *(target.data as *mut WindowData) };
        if !data.view.has_pages() {
            return false;
        }
        let moved = data
            .view
            .on_wheel(wheel_delta(message.wParam.0), &mut data.wheel);
        if moved == 0 {
            return true;
        }
        data.paint(hwnd);
        data.view.selected_global_index()
    };
    if let Some(index) = selected {
        hook_windows::candidate_host_selected(index);
    }
    true
}

unsafe fn follow_caret(hwnd: HWND, pointer: *mut WindowData) {
    let dismiss = {
        // SAFETY: the caller passes the live data block the window was made with.
        let data = unsafe { &mut *pointer };
        if data.view.is_empty() {
            remove_message_hook(data);
            // SAFETY: the window is live and this is its owner thread.
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_REPOSITION);
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            data.timer = false;
            false
        } else {
            // SAFETY: no arguments; returns the foreground window or null.
            let foreground = unsafe { GetForegroundWindow() }.0 as isize;
            if data.owner_hwnd != 0
                && foreground != data.owner_hwnd
                && foreground != hwnd.0 as isize
            {
                true
            } else {
                if let Some(rect) = hook_windows::caret_rect() {
                    data.anchor = rect_to_win(rect);
                }
                let scale = data.scale(hwnd);
                let theme = data.theme.resolve(system_light_apps());
                let work = data.target_work_area(hwnd);
                let available = max_card_width(&work, scale);
                let repaint = data.surface.is_none()
                    || (data.scale - scale).abs() > f32::EPSILON
                    || data.painted_theme != theme
                    || data.painted_available != available;
                if repaint {
                    data.paint(hwnd);
                } else {
                    data.reposition(hwnd);
                }
                // SAFETY: the window is live and this is its owner thread.
                if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
                    // SAFETY: showing without activation keeps focus in the host.
                    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
                }
                false
            }
        }
    };
    if dismiss {
        hook_windows::candidate_host_dismissed();
    }
}

fn rect_to_win(rect: ScreenRect) -> RECT {
    RECT {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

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
        WM_TIMER => {
            if !pointer.is_null() {
                // SAFETY: the pointer is the live data block for this window.
                unsafe { follow_caret(hwnd, pointer.cast_mut()) };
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
            let selected = if pointer.is_null() {
                None
            } else {
                // SAFETY: as above.
                let data = unsafe { &mut *pointer.cast_mut() };
                if data.hook.is_some() {
                    None
                } else {
                    let moved = data.view.on_wheel(wheel_delta(wparam.0), &mut data.wheel);
                    if moved != 0 {
                        data.paint(hwnd);
                        data.view.selected_global_index()
                    } else {
                        None
                    }
                }
            };
            if let Some(index) = selected {
                hook_windows::candidate_host_selected(index);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            enum Click {
                Selected(usize),
                Row(usize),
            }
            let click = if pointer.is_null() {
                None
            } else {
                // SAFETY: as above.
                let data = unsafe { &mut *pointer.cast_mut() };
                let x = (lparam.0 & 0xffff) as u16 as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xffff) as u16 as i16 as i32;
                match data.popup.hit_test(x, y) {
                    Some(HitTarget::PageDot(page)) => {
                        data.view.go_to_page(page);
                        data.paint(hwnd);
                        data.view.selected_global_index().map(Click::Selected)
                    }
                    Some(HitTarget::Row(row)) => data.view.global_for_slot(row).map(Click::Row),
                    None => None,
                }
            };
            match click {
                Some(Click::Selected(index)) => hook_windows::candidate_host_selected(index),
                Some(Click::Row(index)) => hook_windows::candidate_host_clicked(index),
                None => {}
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            if !pointer.is_null() {
                // SAFETY: the message's lParam is zero or a wide string owned by
                // the sender for the duration of the call.
                if unsafe { is_immersive_color_change(lparam) } {
                    // SAFETY: as above.
                    let data = unsafe { &mut *pointer.cast_mut() };
                    if !data.view.is_empty() {
                        data.paint(hwnd);
                    }
                }
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            set_user_data(hwnd, 0);
            LRESULT(0)
        }
        // SAFETY: every message not handled above belongs to the default procedure.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// The sending half of the hook candidate host.
///
/// It is deliberately tiny and thread-safe: the hook thread only posts a
/// snapshot into the bounded bridge and wakes the UI loop. The real popup,
/// renderer and font cache live in the UI thread's [`POPUP`] slot and are
/// created on the first suggestion.
pub struct HookCandidateHost {
    ui: UiSender,
}

struct Popup {
    hwnd: usize,
    data: usize,
}

impl Popup {
    fn handle(&self) -> Option<HWND> {
        (self.hwnd != 0).then_some(HWND(self.hwnd as *mut c_void))
    }

    fn block_mut(&mut self) -> Option<&mut WindowData> {
        (self.data != 0).then(|| {
            // SAFETY: the block is owned by this popup on the UI thread.
            unsafe { &mut *(self.data as *mut WindowData) }
        })
    }

    fn create(&mut self) -> bool {
        if self.hwnd != 0 {
            return true;
        }
        if !ensure_class() {
            return false;
        }
        let data = Box::into_raw(Box::new(WindowData::new()));
        let instance = unsafe { GetModuleHandleW(None) }.map(HINSTANCE::from).ok();
        // SAFETY: the class is registered and the data outlives the window.
        let Ok(hwnd) = (unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                class_name(),
                PCWSTR::null(),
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
        set_user_data(hwnd, data as usize);
        // Slint/winit is not involved in this native popup, but applying the
        // shared helper here keeps every floating surface on the same style
        // contract and removes WS_EX_APPWINDOW defensively.
        apply_floating_window_styles(hwnd);
        self.hwnd = hwnd.0 as usize;
        self.data = data as usize;
        true
    }

    fn show(&mut self, card: CandidateCard) {
        if card.items.len() < 2 {
            self.hide();
            return;
        }
        // An anchor at the origin is the unvalidated default, not a caret.
        if card.anchor.left == 0
            && card.anchor.top == 0
            && card.anchor.right == 0
            && card.anchor.bottom == 0
        {
            self.hide();
            return;
        }
        if !self.create() {
            return;
        }
        let Some(hwnd) = self.handle() else {
            return;
        };
        let Some(data) = self.block_mut() else {
            return;
        };
        data.view.set_items(card.items, card.active);
        data.anchor = rect_to_win(card.anchor);
        // SAFETY: no arguments; returns the foreground window or null.
        data.owner_hwnd = unsafe { GetForegroundWindow() }.0 as isize;
        data.theme = match card.theme {
            CardTheme::Auto => ThemePreference::Auto,
            CardTheme::Light => ThemePreference::Light,
            CardTheme::Dark => ThemePreference::Dark,
        };
        data.paint(hwnd);
        // SAFETY: the window is live; showing without activation keeps focus in
        // the host document.
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        }
        if !data.timer {
            // SAFETY: the popup is a real window on this thread.
            let set = unsafe { SetTimer(Some(hwnd), TIMER_REPOSITION, REPOSITION_MS, None) };
            data.timer = set != 0;
        }
        install_message_hook(data, hwnd);
    }

    fn set_selected(&mut self, index: usize) {
        let Some(hwnd) = self.handle() else {
            return;
        };
        let Some(data) = self.block_mut() else {
            return;
        };
        data.view.select_global(index);
        data.paint(hwnd);
    }

    fn hide(&mut self) {
        let Some(hwnd) = self.handle() else {
            return;
        };
        // SAFETY: the window is live.
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_REPOSITION);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        if let Some(data) = self.block_mut() {
            remove_message_hook(data);
            data.timer = false;
            data.tracking = false;
            data.wheel = 0;
            data.view.clear();
            data.popup = RenderedPopup::default();
            data.surface = None;
            data.renderer.clear_glyph_cache();
            data.placed = None;
        }
    }

    fn destroy(&mut self) {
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

impl CandidateHost for HookCandidateHost {
    fn show(&self, card: CandidateCard) {
        self.ui.show_candidates(card);
    }

    fn set_selected(&self, index: usize) {
        self.ui.send(UiEvent::SetCandidateSelection(index));
    }

    fn hide(&self) {
        self.ui.hide_candidates();
    }

    fn activity(&self) {
        self.ui.note_typing();
    }

    fn word_committed(&self) {
        self.ui.send(UiEvent::TrimWorkingSet);
    }
}

/// Shows or replaces the candidate card on the UI thread.
pub fn show_candidates(card: CandidateCard) {
    cancel_release();
    POPUP.with(|slot| slot.borrow_mut().show(card));
}

/// Moves the card highlight to a whole-list row on the UI thread.
pub fn set_candidate_selection(index: usize) {
    cancel_release();
    POPUP.with(|slot| slot.borrow_mut().set_selected(index));
}

/// Hides the candidate card immediately and releases its heavy resources.
///
/// `Popup::hide` clears the view, DIB surface, rendered pixels and glyph cache
/// before returning. The empty native window and font database are retained
/// for [`RELEASE_AFTER_HIDE`] so a stream of words does not rebuild them per
/// word; after that short idle grace the popup shell is destroyed and the
/// working set is trimmed asynchronously. No work happens on the hook thread.
pub fn hide_candidates() {
    POPUP.with(|slot| slot.borrow_mut().hide());
    schedule_release();
    crate::memory::trim_process_memory_async();
}

/// Destroys the lazily-created popup and releases its fonts and surface.
///
/// Must be called on the UI thread when the event loop is ending. After this
/// returns the slot is empty, so a later candidate event creates a fresh popup.
pub fn shutdown() {
    cancel_release();
    POPUP.with(|slot| slot.borrow_mut().destroy());
}

fn cancel_release() {
    RELEASE_GENERATION.with(|generation| {
        generation.set(generation.get().wrapping_add(1));
    });
}

/// Destroys the empty popup shell after a short idle grace, unless another
/// word started in the meantime.
fn schedule_release() {
    let generation = RELEASE_GENERATION.with(|slot| {
        let next = slot.get().wrapping_add(1);
        slot.set(next);
        next
    });
    slint::Timer::single_shot(RELEASE_AFTER_HIDE, move || {
        if RELEASE_GENERATION.with(Cell::get) != generation {
            return;
        }
        POPUP.with(|slot| slot.borrow_mut().destroy());
        crate::memory::trim_process_memory_async();
    });
}

/// Installs the hook candidate host for the dedicated hook thread.
///
/// Must be called on the UI thread before the hook engine is spawned. The
/// popup itself is not created here: it is strictly lazy and appears only when
/// the first real candidate list arrives.
#[must_use]
pub fn install(ui: UiSender) -> Arc<HookCandidateHost> {
    let host = Arc::new(HookCandidateHost { ui });
    hook_windows::set_candidate_host(Arc::clone(&host) as Arc<dyn CandidateHost>);
    host
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thread_safe_host_only_posts_snapshots_to_the_bridge() {
        let (sender, receiver) = crate::event_bridge::channel(8, || {});
        let host = HookCandidateHost { ui: sender };
        let card = CandidateCard::from_items(
            [String::from("আমি"), String::from("আমার")],
            0,
            ScreenRect {
                left: 10,
                top: 20,
                right: 11,
                bottom: 40,
            },
            CardTheme::Auto,
        );

        CandidateHost::show(&host, card);
        CandidateHost::set_selected(&host, 1);
        CandidateHost::hide(&host);
        CandidateHost::activity(&host);
        CandidateHost::word_committed(&host);

        let mut events = Vec::new();
        receiver.drain(|event| events.push(event));
        assert!(matches!(events[0], UiEvent::ShowCandidates(_)));
        assert!(matches!(events[1], UiEvent::SetCandidateSelection(1)));
        assert!(matches!(events[2], UiEvent::HideCandidates));
        assert!(matches!(events[3], UiEvent::TrimWorkingSet));
        assert_eq!(receiver.activity_generation(), 1);
        // This test never creates an HWND, proving the producer half is
        // independent of the UI thread's popup ownership.
        assert_eq!(events.len(), 4);
    }
}
