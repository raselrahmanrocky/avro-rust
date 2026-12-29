//! The Top Bar's fade while it is inactive (`docs/DECISIONS.md` R-D53).
//!
//! The original bar is a **layered** window — measured `WS_EX_LAYERED` on
//! `TTopBar` (`docs/REVERSE_ENGINEERING.md` §3) — and its
//! `TopBarTransparencyLevel` is applied with `SetLayeredWindowAttributes`, which
//! is the only way a Win32 window can be made uniformly translucent. Slint 1.17
//! has no per-window opacity property and does not hand out the native handle,
//! so this module does both halves itself:
//!
//! * [`alpha_for`] clamps the stored 0–255 transparency level to the alpha
//!   `LWA_ALPHA` takes directly, as the original's `AlphaBlendValue` does. It is
//!   pure, so every value is testable on any platform.
//! * [`apply`] finds this process's bar window **by its title** and sets that
//!   alpha. Finding it by title is deliberate: it avoids a private Slint API and
//!   a `windows`-crate dependency, and the title is this crate's own string
//!   (`CUSTOMIZE`… no — `Avro Top Bar`, see [`WINDOW_TITLE`]).
//! * [`presence`] reads the same Win32 facts the original's `TransparencyTimer`
//!   reads: whether the pointer is inside the bar window and whether the bar is
//!   the foreground window. The controller owns the 5-second idle delay and the
//!   50-alpha fade; this module only reports the OS facts.
//!
//! Off Windows, [`apply`] does nothing and says so, because every other
//! platform's window server handles compositing differently and this project
//! does not claim a fade there.
//!
//! A failure is never fatal: a bar that cannot be made translucent is a bar with
//! its full opacity, which is the state it starts in.

/// The title this crate gives its bar window, which is how [`apply`] finds it.
pub const WINDOW_TITLE: &str = crate::window_presentation::TOP_BAR_TITLE;

/// The alpha change of one fade step, as the original's `+50` / `-50` loop.
pub const FADE_STEP: u8 = 50;

/// What the original's timer reads from Win32 for its activity test.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Presence {
    /// The pointer is inside the bar window's screen rectangle.
    pub inside: bool,
    /// The bar window is the foreground window.
    pub foreground: bool,
}

/// The alpha `LWA_ALPHA` wants for a stored 0–255 level.
///
/// The original stores `TopBarTransparencyLevel = 80` and assigns it straight to
/// `AlphaBlendValue`, so the dialog's 0–255 slider is already the alpha byte:
/// 0 is clear and 255 is fully opaque.
#[must_use]
pub fn alpha_for(level: u8) -> u8 {
    level
}

/// The opacity a bar should have right now.
///
/// `active` is "the pointer is over the bar or one of its menus"; `fade` is the
/// user's setting. An active bar is always fully opaque and so is a bar with the
/// fade switched off, which is why this is one function instead of a condition
/// written at each call site.
#[must_use]
pub fn alpha_for_state(active: bool, fade: bool, level: u8) -> u8 {
    if active || !fade {
        255
    } else {
        alpha_for(level)
    }
}

/// One 50-alpha step toward `target`, clamped exactly as the original's
/// `AlphaBlendValue` loop clamps it.
#[must_use]
pub fn next_alpha(current: u8, target: u8) -> u8 {
    if current < target {
        current.saturating_add(FADE_STEP).min(target)
    } else if current > target {
        current.saturating_sub(FADE_STEP).max(target)
    } else {
        current
    }
}

/// Applies `alpha` to this process's bar window.
///
/// Returns whether the window was found and the call succeeded. A caller that
/// ignores the answer is still correct: the bar simply stays at its current
/// opacity.
pub fn apply(alpha: u8) -> bool {
    imp::apply(WINDOW_TITLE, alpha)
}

/// Reads the pointer and foreground facts for the bar window, or `None` when
/// the window does not exist yet or the platform has no such probe.
#[must_use]
pub fn presence() -> Option<Presence> {
    imp::presence(WINDOW_TITLE)
}

/// Returns focus to the last application window when the bar window itself
/// became foreground, which is what showing the bar can do before its
/// no-activate style is applied.
pub fn release_foreground_to_app() {
    imp::release_foreground_to_app(WINDOW_TITLE);
}

/// The left, right and middle mouse buttons, down or up, or `None` off Windows.
#[must_use]
pub fn mouse_buttons() -> Option<[bool; 3]> {
    imp::mouse_buttons()
}

/// The last mouse button-down recorded by the global mouse hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClickInfo {
    /// Screen X of the press.
    pub x: i32,
    /// Screen Y of the press.
    pub y: i32,
    /// Whether the press was the left mouse button.
    pub left: bool,
}

/// Takes the last outside button-down recorded by the mouse hook, in screen
/// coordinates. `None` when no button went down since the previous call.
#[must_use]
pub fn take_click() -> Option<(i32, i32)> {
    imp::take_click()
}

/// Takes the last button-down with its button, in screen coordinates.
#[must_use]
pub fn take_click_info() -> Option<ClickInfo> {
    imp::take_click_info()
}

/// Enables or disables the Top Bar window while a native popup is active.
///
/// A disabled bar still lets Windows dismiss the popup on an outside click, but
/// does not queue that click into Slint's pointer state; the menu layer then
/// forwards a click that landed on a control after the popup closes.
pub fn set_bar_enabled(enabled: bool) {
    imp::set_bar_enabled(WINDOW_TITLE, enabled);
}

/// Keeps the Top Bar in the topmost band after a native popup closes.
pub fn raise_bar() {
    imp::raise_bar(WINDOW_TITLE);
}

/// Invalidates the Top Bar so Slint repaints it after a native menu closes.
pub fn invalidate_bar() {
    imp::invalidate_bar(WINDOW_TITLE);
}

/// Posts a mouse-move at the real cursor after re-enabling the bar, making
/// Slint recompute which control is highlighted.
pub fn refresh_pointer() {
    imp::refresh_pointer(WINDOW_TITLE);
}

/// Whether a screen point is inside the bar window, or `None` when the window
/// does not exist yet or the platform has no such probe.
#[must_use]
pub fn window_contains(x: i32, y: i32) -> Option<bool> {
    imp::window_contains(WINDOW_TITLE, x, y)
}

/// Marks whether a native popup menu is currently tracked on this thread.
pub fn set_native_menu_active(active: bool) {
    imp::set_native_menu_active(active);
}

/// Takes whether the mouse hook already dismissed a native menu to start a
/// native bar drag from the same press.
#[must_use]
pub fn take_drag_handoff() -> bool {
    imp::take_drag_handoff()
}

/// Whether any button went from up to down between two polls.
#[must_use]
pub fn new_button_press(previous: [bool; 3], current: [bool; 3]) -> bool {
    previous
        .iter()
        .zip(current.iter())
        .any(|(was_down, is_down)| !was_down && *is_down)
}

#[cfg(windows)]
mod imp {
    //! The Win32 half: find the bar and make it translucent.

    /// `LWA_ALPHA`: use the alpha byte rather than a colour key.
    const LWA_ALPHA: u32 = 0x2;
    /// `GWL_EXSTYLE`: which style word the extended flags live in.
    const GWL_EXSTYLE: i32 = -20;
    /// `WS_EX_LAYERED`: the bit a window needs before it can have an alpha at
    /// all. Slint does not set it — the window Slint opens is a plain topmost
    /// popup — so this module adds it before asking for the alpha.
    const WS_EX_LAYERED: i32 = 0x0008_0000;
    /// What the enumeration collects: the process it wants and what it finds.
    struct Search<'a> {
        /// The process whose windows are candidates.
        pid: u32,
        /// The title a candidate must carry.
        title: &'a str,
        /// The window that matched, if one did.
        found: isize,
    }

    use std::cell::Cell;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};

    /// `WH_MOUSE_LL`: the low-level mouse hook that sees every click.
    const WH_MOUSE_LL: i32 = 14;

    /// A Win32 point, used by `GetCursorPos` and the mouse hook.
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    /// The low-level mouse hook's `MSLLHOOKSTRUCT`.
    #[repr(C)]
    struct MsllHookStruct {
        pt: Point,
        mouse_data: u32,
        flags: u32,
        time: u32,
        extra_info: usize,
    }

    static HOOK: AtomicIsize = AtomicIsize::new(0);
    static CLICK_PENDING: AtomicBool = AtomicBool::new(false);
    static CLICK_X: AtomicI32 = AtomicI32::new(0);
    static CLICK_Y: AtomicI32 = AtomicI32::new(0);
    static CLICK_LEFT: AtomicBool = AtomicBool::new(false);
    static NATIVE_MENU_ACTIVE: AtomicBool = AtomicBool::new(false);
    static DRAG_HANDOFF: AtomicBool = AtomicBool::new(false);

    /// A Win32 screen rectangle, used by `GetWindowRect`.
    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    thread_local! {
        /// The bar window handle found once per UI thread.
        static WINDOW: Cell<isize> = const { Cell::new(0) };
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumWindows(
            callback: Option<unsafe extern "system" fn(isize, isize) -> i32>,
            parameter: isize,
        ) -> i32;
        fn GetWindowThreadProcessId(window: isize, pid: *mut u32) -> u32;
        fn IsWindow(window: isize) -> i32;
        fn IsWindowVisible(window: isize) -> i32;
        fn EnableWindow(window: isize, enable: i32) -> i32;
        fn GetWindowTextW(window: isize, buffer: *mut u16, length: i32) -> i32;
        fn GetWindowLongW(window: isize, index: i32) -> i32;
        fn SetWindowLongW(window: isize, index: i32, value: i32) -> i32;
        fn SetLayeredWindowAttributes(window: isize, key: u32, alpha: u8, flags: u32) -> i32;
        fn GetCursorPos(point: *mut Point) -> i32;
        fn GetWindowRect(window: isize, rect: *mut Rect) -> i32;
        fn InvalidateRect(window: isize, rect: *const Rect, erase: i32) -> i32;
        fn ScreenToClient(window: isize, point: *mut Point) -> i32;
        fn PostMessageW(window: isize, message: u32, wparam: usize, lparam: isize) -> i32;
        fn GetForegroundWindow() -> isize;
        fn SetForegroundWindow(window: isize) -> i32;
        fn GetAsyncKeyState(key: i32) -> i16;
        fn SetWindowsHookExW(
            kind: i32,
            procedure: Option<unsafe extern "system" fn(i32, usize, isize) -> isize>,
            module: isize,
            thread: u32,
        ) -> isize;
        fn CallNextHookEx(hook: isize, code: i32, wparam: usize, lparam: isize) -> isize;
        fn EndMenu() -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
        fn GetModuleHandleW(name: *const u16) -> isize;
    }

    /// Records any mouse button going down, wherever it lands.
    unsafe extern "system" fn mouse_hook(code: i32, wparam: usize, lparam: isize) -> isize {
        // `WM_LBUTTONDOWN`, `WM_RBUTTONDOWN`, `WM_MBUTTONDOWN` and their
        // non-client forms all dismiss a native popup menu.
        if code >= 0 && lparam != 0 {
            let down = matches!(
                wparam as u32,
                0x0201 | 0x0204 | 0x0207 | 0x00A1 | 0x00A4 | 0x00A7
            );
            if down {
                // SAFETY: `lparam` is a live `MSLLHOOKSTRUCT` for this hook.
                let info = unsafe { &*(lparam as *const MsllHookStruct) };
                let left = matches!(wparam as u32, 0x0201 | 0x00A1);
                CLICK_X.store(info.pt.x, Ordering::Release);
                CLICK_Y.store(info.pt.y, Ordering::Release);
                CLICK_LEFT.store(left, Ordering::Release);
                CLICK_PENDING.store(true, Ordering::Release);
                if left
                    && NATIVE_MENU_ACTIVE.load(Ordering::Acquire)
                    && let Some(window) = bar_window(super::WINDOW_TITLE)
                    && crate::topbar_cursor::is_draggable_screen_point(window, info.pt.x, info.pt.y)
                {
                    DRAG_HANDOFF.store(true, Ordering::Release);
                    // End the nested context popup and its parent popup, then
                    // enable the bar so this same press reaches the caption.
                    // SAFETY: `EndMenu` only ends a menu active on this thread.
                    unsafe {
                        let _ = EndMenu();
                        let _ = EndMenu();
                    }
                    // SAFETY: `window` is this process's live bar window.
                    unsafe {
                        EnableWindow(window, 1);
                    }
                }
            }
        }
        // SAFETY: forwarding to the next hook has no other preconditions.
        unsafe { CallNextHookEx(0, code, wparam, lparam) }
    }

    /// Installs the low-level mouse hook once.
    fn ensure_hook() {
        if HOOK.load(Ordering::Acquire) != 0 {
            return;
        }
        // SAFETY: `GetModuleHandleW(null)` asks for this executable's module.
        let module = unsafe { GetModuleHandleW(std::ptr::null()) };
        // SAFETY: the procedure lives for the process and the hook is global.
        let hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), module, 0) };
        if hook != 0 {
            HOOK.store(hook, Ordering::Release);
        }
    }

    /// The callback `EnumWindows` drives: keep the first visible window of our
    /// process whose title is the bar's.
    ///
    /// # Safety
    ///
    /// `parameter` must be the `&mut Search` the caller passed to `EnumWindows`,
    /// which is the only way this callback is ever invoked.
    unsafe extern "system" fn visit(window: isize, parameter: isize) -> i32 {
        // SAFETY: the caller passes a live `&mut Search` and this callback runs
        // only during that call, on this thread.
        let search = unsafe { &mut *(parameter as *mut Search<'_>) };
        let mut pid = 0_u32;
        // SAFETY: a valid window handle and a live out-pointer.
        unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
        if pid != search.pid {
            return 1;
        }
        // SAFETY: `IsWindowVisible` has no preconditions beyond a handle, which
        // `EnumWindows` just supplied.
        if unsafe { IsWindowVisible(window) } == 0 {
            return 1;
        }
        let mut buffer = [0_u16; 128];
        // SAFETY: the buffer is 128 wide and the length passed is its width.
        let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), 128) };
        let Ok(length) = usize::try_from(length) else {
            return 1;
        };
        if length == 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buffer[..length]);
        if title == search.title {
            search.found = window;
            return 0;
        }
        1
    }

    /// Finds the bar window of this process by title.
    fn find(title: &str) -> Option<isize> {
        // SAFETY: `GetCurrentProcessId` is unconditional.
        let pid = unsafe { GetCurrentProcessId() };
        let mut search = Search {
            pid,
            title,
            found: 0,
        };
        // SAFETY: the callback and the `&mut Search` it is given both live for
        // the duration of the call.
        unsafe { EnumWindows(Some(visit), (&raw mut search) as isize) };
        (search.found != 0).then_some(search.found)
    }

    /// Finds the bar window, reusing the handle after the first lookup.
    fn bar_window(title: &str) -> Option<isize> {
        let cached = WINDOW.with(Cell::get);
        if cached != 0 && unsafe { IsWindow(cached) } != 0 {
            return Some(cached);
        }
        let window = find(title)?;
        WINDOW.with(|cell| cell.set(window));
        Some(window)
    }

    /// See [`super::apply`].
    pub(super) fn apply(title: &str, alpha: u8) -> bool {
        let Some(window) = bar_window(title) else {
            return false;
        };
        // One shared helper applies the non-activating tool-window styles
        // (`WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST`, without
        // `WS_EX_APPWINDOW`) and puts the window back into the topmost band.
        // Slint sets `WS_EX_APPWINDOW` and can recreate the HWND after hiding
        // the bar, so this runs on every alpha application.
        crate::window_style::apply_floating_window_styles_raw(window);
        // `WS_EX_LAYERED` is specific to the bar's alpha and is not part of the
        // general floating-window contract, so it is added here.
        //
        // SAFETY: `window` came from `EnumWindows`; the index and value are
        // plain integers.
        let style = unsafe { GetWindowLongW(window, GWL_EXSTYLE) };
        let wanted = style | WS_EX_LAYERED;
        if wanted != style {
            // SAFETY: as above; the previous value is not needed back.
            unsafe { SetWindowLongW(window, GWL_EXSTYLE, wanted) };
        }
        // SAFETY: `window` came from `EnumWindows`, and the three other values
        // are plain integers.
        unsafe { SetLayeredWindowAttributes(window, 0, alpha, LWA_ALPHA) != 0 }
    }

    /// See [`super::release_foreground_to_app`].
    pub(super) fn release_foreground_to_app(title: &str) {
        let Some(window) = bar_window(title) else {
            return;
        };
        // SAFETY: `GetForegroundWindow` takes no arguments.
        if unsafe { GetForegroundWindow() } != window {
            return;
        }
        let app = crate::window_mode::last_app_window();
        if app == 0 || app == window {
            return;
        }
        // SAFETY: `app` is a live window handle verified by `last_app_window`,
        // and this process owns the foreground window so Windows honours the
        // request.
        unsafe { SetForegroundWindow(app) };
    }

    /// See [`super::presence`].
    pub(super) fn presence(title: &str) -> Option<super::Presence> {
        let window = bar_window(title)?;
        let mut point = Point { x: 0, y: 0 };
        let mut rect = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: both out-pointers live for the call.
        let got_point = unsafe { GetCursorPos(&raw mut point) } != 0;
        // SAFETY: as above; `window` is a live handle.
        let got_rect = unsafe { GetWindowRect(window, &raw mut rect) } != 0;
        let inside = got_point
            && got_rect
            && point.x >= rect.left
            && point.x <= rect.right
            && point.y >= rect.top
            && point.y <= rect.bottom;
        // SAFETY: `GetForegroundWindow` takes no arguments and has no
        // preconditions.
        let foreground = unsafe { GetForegroundWindow() } == window;
        Some(super::Presence { inside, foreground })
    }

    /// See [`super::mouse_buttons`].
    pub(super) fn mouse_buttons() -> Option<[bool; 3]> {
        const VK_LBUTTON: i32 = 0x01;
        const VK_RBUTTON: i32 = 0x02;
        const VK_MBUTTON: i32 = 0x04;
        ensure_hook();
        // SAFETY: `GetAsyncKeyState` takes a virtual-key code and has no other
        // preconditions; the high bit means the button is currently down.
        let down = |key: i32| (unsafe { GetAsyncKeyState(key) } as u16 & 0x8000) != 0;
        Some([down(VK_LBUTTON), down(VK_RBUTTON), down(VK_MBUTTON)])
    }

    /// See [`super::take_click`].
    pub(super) fn take_click() -> Option<(i32, i32)> {
        super::take_click_info().map(|click| (click.x, click.y))
    }

    /// See [`super::take_click_info`].
    pub(super) fn take_click_info() -> Option<super::ClickInfo> {
        ensure_hook();
        if CLICK_PENDING.swap(false, Ordering::AcqRel) {
            Some(super::ClickInfo {
                x: CLICK_X.load(Ordering::Acquire),
                y: CLICK_Y.load(Ordering::Acquire),
                left: CLICK_LEFT.load(Ordering::Acquire),
            })
        } else {
            None
        }
    }

    /// See [`super::set_native_menu_active`].
    pub(super) fn set_native_menu_active(active: bool) {
        NATIVE_MENU_ACTIVE.store(active, Ordering::Release);
    }

    /// See [`super::take_drag_handoff`].
    pub(super) fn take_drag_handoff() -> bool {
        DRAG_HANDOFF.swap(false, Ordering::AcqRel)
    }

    /// See [`super::set_bar_enabled`].
    pub(super) fn set_bar_enabled(title: &str, enabled: bool) {
        let Some(window) = bar_window(title) else {
            return;
        };
        // SAFETY: `window` is this process's live Top Bar window.
        unsafe {
            EnableWindow(window, i32::from(enabled));
        }
    }

    /// See [`super::raise_bar`].
    pub(super) fn raise_bar(title: &str) {
        let Some(window) = bar_window(title) else {
            return;
        };
        // A native popup can hand the topmost slot to another window; restore
        // the bar's non-activating topmost contract without stealing focus.
        crate::window_style::apply_floating_window_styles_raw(window);
    }

    /// See [`super::invalidate_bar`].
    pub(super) fn invalidate_bar(title: &str) {
        let Some(window) = bar_window(title) else {
            return;
        };
        // SAFETY: `window` is this process's live Top Bar window and a null
        // rectangle invalidates its whole client area.
        unsafe {
            let _ = InvalidateRect(window, std::ptr::null(), 0);
        }
    }

    /// See [`super::refresh_pointer`].
    pub(super) fn refresh_pointer(title: &str) {
        let Some(window) = bar_window(title) else {
            return;
        };
        let mut point = Point { x: 0, y: 0 };
        // SAFETY: `point` is a live out-structure.
        if unsafe { GetCursorPos(&raw mut point) } == 0 {
            return;
        }
        // SAFETY: `window` is live and `point` is a live in-out structure.
        if unsafe { ScreenToClient(window, &raw mut point) } == 0 {
            return;
        }
        let lparam = (((point.y as u32) << 16) | ((point.x as u32) & 0xffff)) as isize;
        // SAFETY: `window` is live; the mouse-move is only a pointer refresh.
        unsafe {
            let _ = PostMessageW(window, 0x0200, 0, lparam);
        }
    }

    /// See [`super::window_contains`].
    pub(super) fn window_contains(title: &str, x: i32, y: i32) -> Option<bool> {
        let window = bar_window(title)?;
        let mut rect = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: the out-pointer lives for the call and `window` is live.
        let got_rect = unsafe { GetWindowRect(window, &raw mut rect) } != 0;
        Some(got_rect && x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom)
    }
}

#[cfg(not(windows))]
mod imp {
    //! Every other platform: no fade, and no claim of one.

    /// See [`super::apply`]; false means "this platform does not fade the bar".
    pub(super) fn apply(_title: &str, _alpha: u8) -> bool {
        false
    }

    /// Off Windows there is no pointer/foreground probe.
    pub(super) fn presence(_title: &str) -> Option<super::Presence> {
        None
    }

    /// Off Windows there is no bar window to steal focus.
    pub(super) fn release_foreground_to_app(_title: &str) {}

    /// Off Windows there is no global mouse-button poll.
    pub(super) fn mouse_buttons() -> Option<[bool; 3]> {
        None
    }

    /// Off Windows there is no mouse hook.
    pub(super) fn take_click() -> Option<(i32, i32)> {
        None
    }

    /// Off Windows there is no mouse hook.
    pub(super) fn take_click_info() -> Option<super::ClickInfo> {
        None
    }

    /// Off Windows there is no bar window to disable.
    pub(super) fn set_bar_enabled(_title: &str, _enabled: bool) {}

    /// Off Windows there is no bar window to raise.
    pub(super) fn raise_bar(_title: &str) {}

    /// Off Windows there is no bar window to invalidate.
    pub(super) fn invalidate_bar(_title: &str) {}

    /// Off Windows there is no pointer to refresh.
    pub(super) fn refresh_pointer(_title: &str) {}

    /// Off Windows there is no bar-window probe.
    pub(super) fn window_contains(_title: &str, _x: i32, _y: i32) -> Option<bool> {
        None
    }

    /// Off Windows there is no native popup menu.
    pub(super) fn set_native_menu_active(_active: bool) {}

    /// Off Windows there is no drag handoff.
    pub(super) fn take_drag_handoff() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_level_is_the_alpha_lwa_alpha_takes() {
        assert_eq!(alpha_for(0), 0);
        assert_eq!(alpha_for(80), 80);
        assert_eq!(alpha_for(204), 204);
        assert_eq!(alpha_for(255), 255);
    }

    #[test]
    fn an_active_or_unfaded_bar_is_fully_opaque() {
        assert_eq!(alpha_for_state(true, true, 80), 255, "hovering restores it");
        assert_eq!(alpha_for_state(true, false, 80), 255);
        assert_eq!(
            alpha_for_state(false, false, 80),
            255,
            "the fade is off, so nothing fades"
        );
        assert_eq!(
            alpha_for_state(false, true, 80),
            80,
            "inactive and fading: the stored level"
        );
    }

    #[test]
    fn fading_is_fifty_alpha_steps_toward_the_target() {
        let mut alpha = 80;
        let up: Vec<u8> = std::iter::from_fn(|| {
            alpha = next_alpha(alpha, 255);
            (alpha != 255).then_some(alpha)
        })
        .chain(std::iter::once(255))
        .collect();
        assert_eq!(up, vec![130, 180, 230, 255]);

        let mut alpha = 255;
        let down: Vec<u8> = std::iter::from_fn(|| {
            alpha = next_alpha(alpha, 80);
            (alpha != 80).then_some(alpha)
        })
        .chain(std::iter::once(80))
        .collect();
        assert_eq!(down, vec![205, 155, 105, 80]);
        assert_eq!(next_alpha(80, 80), 80);
    }

    #[test]
    fn a_new_button_down_is_a_press_and_a_held_button_is_not() {
        assert!(new_button_press(
            [false, false, false],
            [true, false, false]
        ));
        assert!(new_button_press(
            [false, false, false],
            [false, true, false]
        ));
        assert!(!new_button_press(
            [true, false, false],
            [true, false, false]
        ));
        assert!(!new_button_press(
            [false, false, false],
            [false, false, false]
        ));
    }

    #[test]
    fn the_level_is_monotonic() {
        // A slider must never look like it went backwards.
        let mut previous = 0;
        for level in 0..=255_u8 {
            let alpha = alpha_for(level);
            assert!(alpha >= previous, "{level} went down");
            previous = alpha;
        }
    }
}
