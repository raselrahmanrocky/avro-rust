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

use std::cell::Cell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr;
use std::sync::{Arc, Mutex as StdMutex, OnceLock, Weak};

use avro_ui::candidate_model::{CandidateViewModel, ThemeMode, ThemePreference};
use avro_ui::renderer::{CandidateRenderer, HitTarget, RenderOptions, RenderedPopup};

use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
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
use windows::Win32::UI::TextServices::{
    ITfComposition, ITfContext, ITfEditSession, ITfEditSession_Impl, TF_CONTEXT_EDIT_CONTEXT_FLAGS,
    TF_ES_READ, TF_ES_SYNC, TF_SELECTION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, GUITHREADINFO, GWLP_USERDATA,
    GetCursorPos, GetForegroundWindow, GetGUIThreadInfo, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowRect, HC_ACTION, HHOOK, IDC_ARROW, IsWindowVisible, KillTimer, LoadCursorW,
    MA_NOACTIVATE, MSG, PM_REMOVE, RegisterClassExW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_HIDE, SW_SHOWNOACTIVATE, SetTimer, SetWindowLongPtrW,
    SetWindowsHookExW, ShowWindow, ULW_ALPHA, UnhookWindowsHookEx, UpdateLayeredWindow,
    WH_GETMESSAGE, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCDESTROY, WM_NCLBUTTONDOWN, WM_NCRBUTTONDOWN, WM_NULL, WM_RBUTTONDOWN, WM_TIMER,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, Result, implement, w};

use super::service::State;

/// Identifies the reposition timer inside the popup window.
const TIMER_REPOSITION: usize = 1;
/// Fires after the mouse-down message (and its button-up) leaves the queue,
/// so a row commit never injects input while the button is still down.
const TIMER_COMMIT: usize = 2;
/// How often the anchor is re-probed while the list is up, in milliseconds.
const REPOSITION_MS: u32 = 200;
/// The gap between the caret's line and the card, in logical pixels.
const CARD_GAP: f32 = 4.0;
/// The room a card leaves at each edge of the monitor's work area, in physical
/// pixels, so an expanded card never sits flush against the screen edge.
const WORK_AREA_MARGIN_PX: u32 = 12;
/// How far below the pointer the mouse fallback anchor sits, in physical pixels.
const MOUSE_FALLBACK_OFFSET_Y: i32 = 20;
/// The logical-pixel offset from a foreground window's top-left corner where
/// the fallback anchor sits, so custom-rendered hosts still keep the card near
/// the active window instead of a screen corner.
const FOREGROUND_ANCHOR_OFFSET_X: i32 = 12;
/// The vertical logical-pixel offset of the foreground-window fallback anchor.
const FOREGROUND_ANCHOR_OFFSET_Y: i32 = 40;
/// The window class the popup registers.
const CLASS_NAME: &str = "AvroTsfCandidates";
/// A page of words the warm-up card is built from. They are common Bengali
/// words, so the fonts and the glyphs a first suggestion needs are the ones
/// the warm-up has already shaped.
const SAMPLE_WORDS: &[&str] = &["আমি", "আমার", "আমরা", "আমাদের", "আমাকে", "আমারই"];

/// The popup whose card is on screen, and the data a click needs.
#[derive(Clone, Copy)]
struct CardTarget {
    /// The popup's data block, on the thread that owns it.
    data: usize,
    /// The popup window, whose rectangle decides whether the cursor is on the
    /// card.
    hwnd: usize,
}

thread_local! {
    /// The popup that owns the wheel, while that popup is visible.
    ///
    /// `WH_GETMESSAGE` runs on the thread that installed it, so the value is
    /// thread-local by construction: no lock, no pointer handed to another
    /// thread, and nothing leaks when the card hides.
    static CARD_TARGET: Cell<Option<CardTarget>> = const { Cell::new(None) };
}

/// The wheel movement in a `WM_MOUSEWHEEL` message, as signed `WHEEL_DELTA`
/// units.
///
/// `GET_WHEEL_DELTA_WPARAM` reads the high word as a `SHORT`: a notch towards
/// the user is `120`, one away from them is `-120`, and a precise touchpad
/// sends smaller values that add up.
#[must_use]
pub(crate) fn wheel_delta(wparam: usize) -> i32 {
    i32::from(((wparam >> 16) & 0xffff) as u16 as i16)
}

/// The theme Windows is set to, or `None` when the machine never chose one.
///
/// `AppsUseLightTheme` is the *application* mode — the one that decides whether
/// apps and their popups are light or dark — rather than the system mode behind
/// the taskbar and Start. `0` is the dark setting and `1` the light one; a
/// missing value answers `None`, which the design reads as its dark default
/// (R-D41).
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

/// The message Windows broadcasts after the personalisation settings change.
const WM_SETTINGCHANGE: u32 = 0x001A;
/// The area name that broadcast carries when the light/dark choice changed.
const IMMERSIVE_COLOR_SET: &str = "ImmersiveColorSet";

/// The widest card the monitor's work area allows, in physical pixels.
///
/// The card may grow to the screen and no further; a small margin is held back
/// at each edge so the expanded window never sits on a scrollbar or the screen
/// edge. A degenerate work area answers `None`, which leaves only the renderer's
/// own generous fallback (R-D42).
#[must_use]
pub(crate) fn max_card_width(work: &RECT) -> Option<u32> {
    u32::try_from(work.right - work.left)
        .ok()
        .map(|width| width.saturating_sub(WORK_AREA_MARGIN_PX))
        .filter(|width| *width > 0)
}

/// Answers whether a `WM_SETTINGCHANGE` broadcast says the light/dark choice
/// changed.
///
/// Windows sends `WM_SETTINGCHANGE` for many settings and names the area in
/// `lParam`; `"ImmersiveColorSet"` is the one that means the user switched
/// between light and dark mode. Repainting on every broadcast would redraw the
/// card for wallpapers and fonts too, so the area name is what decides.
///
/// # Safety
///
/// `lparam` must be either zero or a NUL-terminated wide string that stays
/// alive for the call, which is what the message contract guarantees.
pub(crate) unsafe fn is_immersive_color_change(lparam: LPARAM) -> bool {
    let pointer = lparam.0 as *const u16;
    if pointer.is_null() {
        return false;
    }
    // A bounded read: the area name is a static string Windows owns, and a
    // malformed one must not walk off the end.
    let mut length = 0usize;
    while length < IMMERSIVE_COLOR_SET.len() + 1 {
        // SAFETY: the caller guarantees a NUL-terminated string; the bound
        // above keeps the scan finite even if it is not.
        if unsafe { *pointer.add(length) } == 0 {
            break;
        }
        length += 1;
    }
    // SAFETY: `length` counts a valid prefix of the string the caller vouched
    // for, and the comparison only reads it.
    let area = unsafe { std::slice::from_raw_parts(pointer, length) };
    area == IMMERSIVE_COLOR_SET.encode_utf16().collect::<Vec<u16>>()
}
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
    if y + card.1 > work.bottom {
        // No room below the caret: sit above the line instead.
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

/// Takes the wheel for the card while the card is on screen.
///
/// The popup is `WS_EX_NOACTIVATE`, so it is never the focus window and Windows
/// sends `WM_MOUSEWHEEL` to the document instead: the popup's own handler never
/// sees a wheel, and Word scrolls (and reflows) the page under the card while
/// the user is trying to page the list. A `WH_GETMESSAGE` hook on the TSF
/// thread sees the message before it is dispatched, so the card can take the
/// wheel it is under. The hook lives only as long as the card is visible.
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

/// Gives the wheel back and unhooks the thread.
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

/// Flips the card by the wheel's notches and keeps the engine's list on the row
/// the new page shows.
///
/// The document is not touched: a page flip is not a choice, and an edit
/// session requested from the message pump (or from a window procedure) is
/// refused by Word. The next key - Space, Enter or an arrow - rewrites the
/// whole word the composition shows, so the page the user picked is what is
/// committed.
fn page_by_wheel(data: &mut WindowData, hwnd: HWND, delta: i32) {
    if data.view.is_empty() {
        return;
    }
    let moved = data.view.on_wheel(delta, &mut data.wheel);
    if moved == 0 {
        return;
    }
    if let Some(index) = data.view.selected_global_index() {
        super::service::follow_card_selection(&data.service, data.id, index);
    }
    data.paint(hwnd);
}

/// `WH_GETMESSAGE`: takes the wheel that is over the card, and finishes the word
/// when the user clicks away from it.
///
/// A wheel message over the card is paged by the popup and then turned into
/// `WM_NULL`, so the document under the card neither scrolls nor runs the
/// layout and selection notifications that used to take the card away.
///
/// A button-down anywhere else is **not** swallowed: the host still moves its
/// caret, opens its menu or switches its chat. What the hook does is finish the
/// composition and take the card away *before* the host processes the click,
/// which is the only warning a single-HWND application gives (R-D45).
///
/// The hook is called twice for every message an application peeks before it
/// removes, and only the `PM_REMOVE` pass owns the message; [`took_from_queue`]
/// is what keeps one physical notch from being paged twice.
unsafe extern "system" fn message_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && took_from_queue(wparam.0) {
        let message = lparam.0 as *mut MSG;
        if !message.is_null() {
            // SAFETY: a `WH_GETMESSAGE` hook is handed the live MSG the thread
            // is about to dispatch, and may edit it.
            let message = unsafe { &mut *message };
            if message.message == WM_MOUSEWHEEL && take_wheel(message) {
                // The message has left the queue, so neutralising this copy is
                // what stops the host from scrolling: it dispatches `WM_NULL`,
                // and nothing pages the same notch a second time.
                message.message = WM_NULL;
            } else if let Some((service, id)) = outside_click(message) {
                // The click goes on to the host untouched; the word does not.
                super::service::commit_and_dismiss(&service, Some(id));
            }
        }
    }
    // SAFETY: the arguments are the ones this hook was called with.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// The button-down messages that mean the user clicked somewhere.
pub(crate) const CLICK_MESSAGES: [u32; 5] = [
    WM_LBUTTONDOWN,
    WM_RBUTTONDOWN,
    WM_MBUTTONDOWN,
    WM_NCLBUTTONDOWN,
    WM_NCRBUTTONDOWN,
];

/// Whether `message` is a button-down.
#[must_use]
pub(crate) fn is_click(message: u32) -> bool {
    CLICK_MESSAGES.contains(&message)
}

/// Whether a click message's `lParam` already holds screen coordinates.
///
/// A client message carries the cursor in the target window's own space, and a
/// non-client one carries it on the screen. Reading the wrong one puts the click
/// in the popup's rectangle that it never touched.
#[must_use]
pub(crate) fn click_is_screen_coords(message: u32) -> bool {
    matches!(message, WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN)
}

/// The two words of a click message's `lParam`, as signed coordinates.
#[must_use]
pub(crate) fn click_point(lparam: isize) -> (i32, i32) {
    let x = (lparam & 0xffff) as u16 as i16 as i32;
    let y = ((lparam >> 16) & 0xffff) as u16 as i16 as i32;
    (x, y)
}

/// Whether `point` is outside `rect`, using `PtInRect`'s half-open edges.
#[must_use]
pub(crate) fn point_outside(point: (i32, i32), rect: &RECT) -> bool {
    point.0 < rect.left || point.0 >= rect.right || point.1 < rect.top || point.1 >= rect.bottom
}

/// The card whose popup the click landed outside of, with what the commit needs.
///
/// `None` when no card is showing, when the message is not a click, or when the
/// click was inside the card - a click on a row or a page dot is the popup's
/// own, and closing the card under it would make selection impossible.
fn outside_click(message: &MSG) -> Option<(Weak<StdMutex<State>>, usize)> {
    if !is_click(message.message) {
        return None;
    }
    let target = CARD_TARGET.with(Cell::get)?;
    let hwnd = HWND(target.hwnd as *mut c_void);
    if hwnd.0.is_null() {
        return None;
    }
    let mut rect = RECT::default();
    // SAFETY: the window is live while its hook is installed.
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return None;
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
            return None;
        }
        (client.x, client.y)
    };
    if !point_outside(point, &rect) {
        return None;
    }
    // SAFETY: the pointer is the data block of the popup that installed the
    // hook. Only the two fields the commit needs are copied out, because
    // finishing the word hides the card and mutates that block.
    let data = unsafe { &*(target.data as *const WindowData) };
    Some((data.service.clone(), data.id))
}

/// Whether a `WH_GETMESSAGE` notification is the pass that took the message out
/// of the queue.
///
/// `GetMsgProc` runs twice for a message an application peeks before removing:
/// once with `PM_NOREMOVE` and once with `PM_REMOVE`. A `PeekMessage` with
/// `PM_NOREMOVE` hands back a *copy* and leaves the queue untouched, so an edit
/// on that pass is thrown away and the real message arrives again on the
/// `PM_REMOVE` pass. A card that paged both passes stepped twice for one
/// physical notch - on a three-page list that is `1 -> 3` and `3 -> 1`, with the
/// page in between never shown - so the hook owns only the pass that removed
/// the message.
#[must_use]
pub(crate) fn took_from_queue(wparam: usize) -> bool {
    wparam as u32 & PM_REMOVE.0 != 0
}

/// Answers whether the wheel belongs to the card, and pages it when it does.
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
    // A wheel message carries the cursor's screen position; a synthesized one
    // can leave it at zero, where the live cursor is the right answer.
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
    // SAFETY: the pointer is the data block of the popup that installed the
    // hook; the hook runs on that popup's thread while its card is visible.
    let data = unsafe { &mut *(target.data as *mut WindowData) };
    if !data.view.has_pages() {
        // A card with nothing to page leaves the wheel to the document, so a
        // list of two words does not swallow a scroll it cannot use.
        return false;
    }
    page_by_wheel(data, hwnd, wheel_delta(message.wParam.0));
    true
}

/// A context that may cross an apartment boundary.
struct SendContext(ITfContext);

// SAFETY: TSF hands the context to the same apartment, and every call this
// module makes happens on the thread that owns it.
unsafe impl Send for SendContext {}
// SAFETY: as above.
unsafe impl Sync for SendContext {}

/// A composition that may travel into the edit session that probes it.
struct SendComposition(ITfComposition);

// SAFETY: as with `SendContext`, the interface is only used on the apartment
// thread that owns it.
unsafe impl Send for SendComposition {}
// SAFETY: as above.
unsafe impl Sync for SendComposition {}

/// One read-only edit session that answers where the caret is.
#[implement(ITfEditSession)]
struct AnchorProbe {
    context: SendContext,
    composition: Option<SendComposition>,
    bounds: Option<RECT>,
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
        // Some hosts lay out an active composition but answer the selection
        // with an empty rectangle. The composition range describes the same
        // preedit, so its extent supplies the anchor; the popup belongs at the
        // preedit's end, not its start.
        if !found || !valid_anchor_in_window(&rect, self.bounds.as_ref()) {
            if let Some(composition) = self.composition.as_ref() {
                // SAFETY: the composition is live in this edit session.
                if let Ok(range) = unsafe { composition.0.GetRange() } {
                    let mut extent = RECT::default();
                    let mut clipped = BOOL(0);
                    // SAFETY: the range and view belong to the same context and
                    // the cookie is the one the framework passed in.
                    if unsafe { view.GetTextExt(ec, &range, &mut extent, &mut clipped) }.is_ok()
                        && valid_anchor_in_window(&extent, self.bounds.as_ref())
                    {
                        rect = anchor_at_end(&extent);
                        found = true;
                    }
                }
            }
        }
        // A host without a layout, or one that reports the zero rectangle or
        // a rectangle outside the foreground window, has not given a usable
        // caret. The caller falls back to the window caret and then to the
        // foreground window's top-left corner; the screen extent is never a
        // caret.
        if !found || !valid_anchor_in_window(&rect, self.bounds.as_ref()) {
            return Ok(());
        }
        if let Ok(mut slot) = self.rect.lock() {
            *slot = Some(rect);
        }
        Ok(())
    }
}

/// The anchor at the far edge of a range extent, keeping its vertical span.
pub(crate) fn anchor_at_end(extent: &RECT) -> RECT {
    RECT {
        left: extent.right,
        top: extent.top,
        right: extent.right,
        bottom: extent.bottom,
    }
}

/// The virtual screen rectangle Windows reports, in physical pixels.
fn virtual_screen() -> RECT {
    // SAFETY: metric queries have no preconditions.
    let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    // SAFETY: as above.
    let top = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    // SAFETY: as above.
    let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    // SAFETY: as above.
    let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

/// Whether `rect` is a real caret or text extent rather than an empty or
/// off-screen default.
#[must_use]
pub(crate) fn valid_anchor(rect: &RECT) -> bool {
    if rect.right < rect.left || rect.bottom < rect.top {
        return false;
    }
    if rect.right == rect.left && rect.bottom == rect.top {
        return false;
    }
    let screen = virtual_screen();
    if screen.right <= screen.left || screen.bottom <= screen.top {
        return true;
    }
    rect.left >= screen.left
        && rect.left < screen.right
        && rect.top >= screen.top
        && rect.top < screen.bottom
        && rect.bottom >= screen.top
        && rect.bottom <= screen.bottom
}

/// Whether `rect` lies inside `bounds`.
#[must_use]
pub(crate) fn anchor_in_bounds(rect: &RECT, bounds: &RECT) -> bool {
    rect.left >= bounds.left
        && rect.right <= bounds.right
        && rect.top >= bounds.top
        && rect.bottom <= bounds.bottom
}

/// Whether `rect` is a non-empty caret inside the foreground window, or inside
/// a valid monitor work area when no foreground bounds are available.
#[must_use]
pub(crate) fn valid_anchor_in_window(rect: &RECT, bounds: Option<&RECT>) -> bool {
    if !valid_anchor(rect) {
        return false;
    }
    match bounds {
        Some(bounds) => anchor_in_bounds(rect, bounds),
        None => {
            let work = work_area(HWND::default(), rect);
            if work.right > work.left && work.bottom > work.top {
                anchor_in_bounds(rect, &work)
            } else {
                true
            }
        }
    }
}

/// The foreground window, or a null handle when Windows has none.
fn foreground_window() -> HWND {
    // SAFETY: no arguments; returns the foreground window or null.
    unsafe { GetForegroundWindow() }
}

/// The visible frame of `hwnd` in physical screen pixels, preferring DWM's
/// extended frame bounds and falling back to `GetWindowRect`.
fn window_bounds(hwnd: HWND) -> Option<RECT> {
    if hwnd.0.is_null() {
        return None;
    }
    let mut rect = RECT::default();
    // SAFETY: `hwnd` is a live window handle and `rect` is writable.
    let dwm = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            ptr::from_mut(&mut rect).cast::<c_void>(),
            std::mem::size_of::<RECT>() as u32,
        )
    };
    if dwm.is_ok() && rect.right > rect.left && rect.bottom > rect.top {
        return Some(rect);
    }
    let mut rect = RECT::default();
    // SAFETY: `hwnd` is live and `rect` is writable.
    (unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok()
        && rect.right > rect.left
        && rect.bottom > rect.top)
        .then_some(rect)
}

/// The DPI scale of a live window, where `1.0` is 96 DPI.
fn dpi_scale(hwnd: HWND) -> f32 {
    if hwnd.0.is_null() {
        return 1.0;
    }
    // SAFETY: `hwnd` is live; zero means no DPI was available.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

/// The top-left fallback anchor for a foreground window, DPI-adjusted.
fn foreground_anchor(foreground: HWND, bounds: Option<&RECT>) -> Option<RECT> {
    let bounds = bounds.copied().or_else(|| window_bounds(foreground))?;
    Some(foreground_anchor_from(&bounds, dpi_scale(foreground)))
}

/// Builds the foreground-window fallback anchor from its bounds and DPI scale.
#[must_use]
pub(crate) fn foreground_anchor_from(bounds: &RECT, scale: f32) -> RECT {
    let x = bounds.left + (FOREGROUND_ANCHOR_OFFSET_X as f32 * scale).round() as i32;
    let y = bounds.top + (FOREGROUND_ANCHOR_OFFSET_Y as f32 * scale).round() as i32;
    RECT {
        left: x,
        top: y,
        right: x,
        bottom: y,
    }
}

/// Asks the host where the caret is, in screen pixels.
///
/// The priority is the host's own text layout (`ITfContextView::GetTextExt`)
/// over the selection and then over an active composition, the window
/// manager's caret (`GetGUIThreadInfo`), the foreground window's DPI-adjusted
/// top-left corner for custom-rendered hosts, and finally the mouse pointer.
/// Every caret candidate must lie inside the foreground window; a popup never
/// falls back to the screen origin.
pub(crate) fn probe_anchor(
    context: &ITfContext,
    tid: u32,
    composition: Option<&ITfComposition>,
) -> Option<RECT> {
    let foreground = foreground_window();
    let bounds = window_bounds(foreground);
    if let Some(rect) = text_ext_anchor(context, tid, composition, bounds.as_ref()) {
        return Some(rect);
    }
    if let Some(caret) = thread_caret(bounds.as_ref()) {
        return Some(caret);
    }
    if let Some(anchor) = foreground_anchor(foreground, bounds.as_ref()) {
        return Some(anchor);
    }
    mouse_anchor()
}

/// The anchor from a synchronous TSF edit session over the selection, or over
/// the active composition when the selection has no valid extent.
fn text_ext_anchor(
    context: &ITfContext,
    tid: u32,
    composition: Option<&ITfComposition>,
    bounds: Option<&RECT>,
) -> Option<RECT> {
    let rect = Arc::new(StdMutex::new(None));
    let probe: ITfEditSession = AnchorProbe {
        context: SendContext(context.clone()),
        composition: composition.map(|composition| SendComposition(composition.clone())),
        bounds: bounds.copied(),
        rect: Arc::clone(&rect),
    }
    .into();
    let flags = TF_CONTEXT_EDIT_CONTEXT_FLAGS(TF_ES_SYNC.0 | TF_ES_READ.0);
    // SAFETY: the context is live and the session is kept alive across the call.
    let _ = unsafe { context.RequestEditSession(tid, &probe, flags) };
    rect.lock().ok().and_then(|slot| *slot)
}

/// The caret rectangle the focused window reports for this thread, mapped
/// from the caret window's client space to the screen.
fn thread_caret(bounds: Option<&RECT>) -> Option<RECT> {
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure is writable and its size field is set.
    if unsafe { GetGUIThreadInfo(0, &mut info) }.is_err() {
        return None;
    }
    if info.hwndCaret.0.is_null()
        || info.rcCaret.right <= info.rcCaret.left
        || info.rcCaret.bottom < info.rcCaret.top
    {
        return None;
    }
    let mut origin = POINT {
        x: info.rcCaret.left,
        y: info.rcCaret.top,
    };
    // SAFETY: the caret window is live and the point is writable.
    if !unsafe { ClientToScreen(info.hwndCaret, &mut origin) }.as_bool() {
        return None;
    }
    let rect = RECT {
        left: origin.x,
        top: origin.y,
        right: origin.x + (info.rcCaret.right - info.rcCaret.left),
        bottom: origin.y + (info.rcCaret.bottom - info.rcCaret.top),
    };
    valid_anchor_in_window(&rect, bounds).then_some(rect)
}

/// The pointer's position, offset below it and kept inside the monitor's work
/// area, as the last-resort anchor when no caret or foreground window can be
/// found.
fn mouse_anchor() -> Option<RECT> {
    let mut point = POINT::default();
    // SAFETY: the out pointer names a live POINT.
    if unsafe { GetCursorPos(&mut point) }.is_err() {
        return None;
    }
    let mut anchor = RECT {
        left: point.x,
        top: point.y + MOUSE_FALLBACK_OFFSET_Y,
        right: point.x,
        bottom: point.y + MOUSE_FALLBACK_OFFSET_Y,
    };
    let work = work_area(HWND::default(), &anchor);
    if work.right > work.left && work.bottom > work.top {
        let x = anchor.left.clamp(work.left, work.right - 1);
        let y = anchor.top.clamp(work.top, work.bottom - 1);
        anchor.left = x;
        anchor.right = x;
        anchor.top = y;
        anchor.bottom = y;
    }
    Some(anchor)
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

    /// Copies premultiplied RGBA pixels into the BGRA section.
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
    /// What the user asked the card to look like: the system, or a fixed
    /// light or dark card (R-D41).
    theme: ThemePreference,
    /// The theme the last paint used, so a `WM_SETTINGCHANGE` can tell whether
    /// the switch changed anything.
    painted_theme: ThemeMode,
    anchor: RECT,
    /// The foreground window that owned the caret when the card was shown, so
    /// DPI scaling and work-area clamping follow the active monitor.
    owner_hwnd: isize,
    /// The context a click commits into. A window built ahead of the first
    /// session has none yet, and `show` fills it in.
    context: Option<SendContext>,
    tid: u32,
    id: usize,
    service: Weak<StdMutex<State>>,
    timer: bool,
    tracking: bool,
    /// The message hook that takes the wheel while the card is visible.
    hook: Option<HHOOK>,
    /// The wheel movement not yet worth a page.
    wheel: i32,
    surface: Option<Surface>,
    /// The last painted card, which is what a click is hit-tested against.
    popup: RenderedPopup,
    /// The scale the last paint used, so the gap and the clamp match it.
    scale: f32,
    painted_available: Option<u32>,
    placed: Option<(i32, i32)>,
    /// The global row a click chose, committed on the next idle timer tick.
    pending_click: Option<usize>,
}

impl WindowData {
    fn new(tid: u32, id: usize, service: &Arc<StdMutex<State>>) -> Self {
        Self {
            view: CandidateViewModel::new(),
            renderer: CandidateRenderer::new(),
            theme: ThemePreference::Auto,
            painted_theme: ThemeMode::Light,
            anchor: RECT::default(),
            owner_hwnd: 0,
            context: None,
            tid,
            id,
            service: Arc::downgrade(service),
            timer: false,
            tracking: false,
            hook: None,
            wheel: 0,
            surface: None,
            popup: RenderedPopup::default(),
            scale: 1.0,
            painted_available: None,
            placed: None,
            pending_click: None,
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

    /// The scale of the monitor the target window is on, where `1.0` is 96 DPI.
    fn scale(&self, hwnd: HWND) -> f32 {
        let target = self.owner_handle(hwnd);
        // SAFETY: the window is live; zero falls back to this popup's DPI.
        let mut dpi = unsafe { GetDpiForWindow(target) };
        if dpi == 0 && target != hwnd {
            // SAFETY: as above.
            dpi = unsafe { GetDpiForWindow(hwnd) };
        }
        if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
    }

    /// The work area of the monitor the target window is on.
    fn target_work_area(&self, hwnd: HWND) -> RECT {
        work_area(self.owner_handle(hwnd), &self.anchor)
    }

    /// Paints the card and blits it onto the layered window.
    fn paint(&mut self, hwnd: HWND) {
        if self.view.is_empty() {
            return;
        }
        let scale = self.scale(hwnd);
        self.scale = scale;
        // The system setting is read on every paint, and the user's preference
        // wins over it, so switching Windows between light and dark shows up on
        // the next frame without restarting the host (R-D41).
        let theme = self.theme.resolve(system_light_apps());
        self.painted_theme = theme;
        // The card may be as wide as the monitor's work area and no wider. The
        // limit is the real screen, not a layout constant, so a long Bengali
        // word expands the card until it is fully visible (R-D42). A small
        // margin is held back so the window never lands on a scrollbar or the
        // very edge of the screen.
        let work = self.target_work_area(hwnd);
        let available = max_card_width(&work);
        self.painted_available = available;
        let options = RenderOptions::new(theme)
            .with_scale(scale)
            .with_max_width(available);
        self.renderer
            .render_into(&self.view, options, &mut self.popup);

        // The size the bitmap is about to have. A page with fewer rows, or a
        // page of shorter words, changes both numbers, so the cached `DIB`
        // section is rebuilt to exactly this size before it is blitted: the
        // window is never asked to show a bitmap of another size, and
        // `UpdateLayeredWindow` is never given a stale one.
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

    /// Blits the cached bitmap onto the layered window at its placed position.
    fn blit(&mut self, hwnd: HWND) {
        let Some(surface) = self.surface.as_ref() else {
            return;
        };
        let work = self.target_work_area(hwnd);
        // `place` works in physical pixels, which is what the window is sized
        // in: a 150% monitor shows a card half again as large as the design, so
        // measuring it against the work area at the design's scale would let it
        // hang past the screen edge.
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
        self.placed = Some((x, y));
    }

    /// Moves the card when its anchor or placement changed without repainting.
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
        remove_message_hook(data);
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
    let composition = data.service.upgrade().and_then(|service| {
        service
            .lock()
            .ok()
            .and_then(|state| state.composition(data.id))
    });
    if let Some(anchor) = probe_anchor(&context.0, data.tid, composition.as_ref()) {
        data.anchor = anchor;
    }
    let scale = data.scale(hwnd);
    let theme = data.theme.resolve(system_light_apps());
    let work = data.target_work_area(hwnd);
    let available = max_card_width(&work);
    let repaint = data.surface.is_none()
        || (data.scale - scale).abs() > f32::EPSILON
        || data.painted_theme != theme
        || data.painted_available != available;
    if repaint {
        data.paint(hwnd);
    } else {
        data.reposition(hwnd);
    }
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
            if wparam.0 == TIMER_COMMIT {
                if !pointer.is_null() {
                    // SAFETY: as above.
                    let data = unsafe { &mut *pointer.cast_mut() };
                    if let Some(index) = data.pending_click.take() {
                        // SAFETY: the popup window is live on this thread.
                        let _ = unsafe { KillTimer(Some(hwnd), TIMER_COMMIT) };
                        super::service::click_candidate(&data.service, data.id, index);
                    }
                }
                return LRESULT(0);
            }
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
            // The hook owns the wheel while the card is visible: it pages the
            // one pass that removed the message and turns that pass into
            // `WM_NULL`, so this arm never sees a wheel the hook handled. It
            // runs only when the hook could not be installed, which makes the
            // two paths exclusive rather than a second handler for one notch.
            if !pointer.is_null() {
                // SAFETY: as above.
                let data = unsafe { &mut *pointer.cast_mut() };
                if data.hook.is_none() {
                    page_by_wheel(data, hwnd, wheel_delta(wparam.0));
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
                        // A dot only flips the card: the page is not a choice,
                        // so no document edit is attempted from a window
                        // procedure. The row the card shows is what Space and
                        // Enter commit, and those replace the whole word.
                        if let Some(index) = data.view.selected_global_index() {
                            super::service::follow_card_selection(&data.service, data.id, index);
                        }
                        data.paint(hwnd);
                    }
                    Some(HitTarget::Row(row)) => {
                        if let Some(index) = data.view.global_for_slot(row) {
                            data.pending_click = Some(index);
                            // SAFETY: the popup window is live on this thread.
                            let _ = unsafe { SetTimer(Some(hwnd), TIMER_COMMIT, 10, None) };
                        }
                    }
                    None => {}
                }
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            // The user switched Windows between light and dark mode (or changed
            // anything else the personalisation area covers). Only the colour
            // set matters here, and only while the card is up: the paint reads
            // the registry itself, so this arm is what makes the switch show
            // without a restart (R-D41).
            if !pointer.is_null() {
                // SAFETY: the message's lParam is zero or a wide string owned
                // by the sender for the duration of the call.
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
    /// What the user asked the card to look like. It is re-read on every show,
    /// so a settings file edited while the profile is active applies to the
    /// next word typed rather than needing a restart.
    pub(crate) theme: ThemePreference,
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
        // A zero anchor is the unvalidated default, never a caret. Hiding is
        // what keeps a suggestion card from appearing at the screen origin.
        if request.anchor.left == 0
            && request.anchor.top == 0
            && request.anchor.right == 0
            && request.anchor.bottom == 0
        {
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
        // SAFETY: no arguments; returns the foreground window or null.
        let foreground = unsafe { GetForegroundWindow() };
        if !foreground.0.is_null() {
            data.owner_hwnd = foreground.0 as isize;
        }
        data.id = request.id;
        data.context = Some(SendContext(request.context.clone()));
        data.tid = request.tid;
        data.service = Arc::downgrade(request.service);
        // The preference is taken on every show, so an edited settings file is
        // honoured without a restart (R-D41).
        data.theme = request.theme;
        data.paint(hwnd);
        // SAFETY: the window is live; showing it without activation keeps the
        // keyboard focus in the host document.
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        }
        if !data.timer {
            // SAFETY: the popup is a real window on this thread.
            let set = unsafe { SetTimer(Some(hwnd), TIMER_REPOSITION, REPOSITION_MS, None) };
            data.timer = set != 0;
        }
        // The wheel over the card belongs to the card from here until it
        // hides.
        install_message_hook(data, hwnd);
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
            let _ = KillTimer(Some(hwnd), TIMER_COMMIT);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        if let Some(data) = self.block_mut() {
            // The hook goes with the card: while it is hidden the thread's
            // message pump pays nothing for a window nobody can point at.
            remove_message_hook(data);
            data.timer = false;
            data.tracking = false;
            data.wheel = 0;
            data.pending_click = None;
            data.view.clear();
            data.popup = RenderedPopup::default();
            data.placed = None;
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
