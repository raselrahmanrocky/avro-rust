//! The Top Bar's fade while it is inactive (`docs/DECISIONS.md` R-D53).
//!
//! The original bar is a **layered** window — measured `WS_EX_LAYERED` on
//! `TTopBar` (`docs/REVERSE_ENGINEERING.md` §3) — and its
//! `TopBarTransparencyLevel` is applied with `SetLayeredWindowAttributes`, which
//! is the only way a Win32 window can be made uniformly translucent. Slint 1.17
//! has no per-window opacity property and does not hand out the native handle,
//! so this module does both halves itself:
//!
//! * [`alpha_for`] turns the stored **percentage** into the 0–255 alpha
//!   `LWA_ALPHA` takes. It is pure, so every value is testable on any platform.
//! * [`apply`] finds this process's bar window **by its title** and sets that
//!   alpha. Finding it by title is deliberate: it avoids a private Slint API and
//!   a `windows`-crate dependency, and the title is this crate's own string
//!   (`CUSTOMIZE`… no — `Avro Top Bar`, see [`WINDOW_TITLE`]).
//!
//! Off Windows, [`apply`] does nothing and says so, because every other
//! platform's window server handles compositing differently and this project
//! does not claim a fade there.
//!
//! A failure is never fatal: a bar that cannot be made translucent is a bar with
//! its full opacity, which is the state it starts in.

/// The title this crate gives its bar window, which is how [`apply`] finds it.
pub const WINDOW_TITLE: &str = "Avro Top Bar";

/// The alpha `LWA_ALPHA` wants for a stored percentage.
///
/// The original stores 0–100 (`TopBarTransparencyLevel = 80` means 80 %), and
/// `LWA_ALPHA` takes 0–255 with 255 fully opaque. The percentage is clamped, so a
/// hand-edited settings file cannot make the bar invisible or ask for more than
/// opaque: 0 % is the floor because a bar a user cannot see is a bar they cannot
/// find again.
#[must_use]
pub fn alpha_for(percent: u8) -> u8 {
    let percent = percent.min(100);
    // Round to nearest so 80 % is 204 and 50 % is 128, not 127 or 203.
    u8::try_from((u16::from(percent) * 255 + 50) / 100).unwrap_or(255)
}

/// The opacity a bar should have right now.
///
/// `active` is "the pointer is over the bar or one of its menus"; `fade` is the
/// user's setting. An active bar is always fully opaque and so is a bar with the
/// fade switched off, which is why this is one function instead of a condition
/// written at each call site.
#[must_use]
pub fn alpha_for_state(active: bool, fade: bool, percent: u8) -> u8 {
    if active || !fade {
        255
    } else {
        alpha_for(percent)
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
    /// `WS_EX_TOOLWINDOW`: keeps the bar out of the taskbar and Alt+Tab, which
    /// the original's `TTopBar` has (`docs/REVERSE_ENGINEERING.md` §3).
    const WS_EX_TOOLWINDOW: i32 = 0x0000_0080;
    /// `WS_EX_APPWINDOW`: forces a taskbar button even for a tool window. Slint
    /// sets it, so it has to come off or the two would fight.
    const WS_EX_APPWINDOW: i32 = 0x0004_0000;

    /// What the enumeration collects: the process it wants and what it finds.
    struct Search<'a> {
        /// The process whose windows are candidates.
        pid: u32,
        /// The title a candidate must carry.
        title: &'a str,
        /// The window that matched, if one did.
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
        fn GetWindowLongW(window: isize, index: i32) -> i32;
        fn SetWindowLongW(window: isize, index: i32, value: i32) -> i32;
        fn SetLayeredWindowAttributes(window: isize, key: u32, alpha: u8, flags: u32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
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

    /// See [`super::apply`].
    pub(super) fn apply(title: &str, alpha: u8) -> bool {
        let Some(window) = find(title) else {
            return false;
        };
        // Two style repairs, both matching the original's window: it is a *tool
        // window* (no taskbar button, not in Alt+Tab) and it is *layered*, which
        // is what lets it have an alpha at all. Slint opens a plain topmost popup
        // and sets `WS_EX_APPWINDOW`, which would keep the taskbar button, so the
        // app-window bit comes off as the tool-window bit goes on.
        //
        // SAFETY: `window` came from `EnumWindows`; the index and value are
        // plain integers.
        let style = unsafe { GetWindowLongW(window, GWL_EXSTYLE) };
        let wanted = (style | WS_EX_LAYERED | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
        if wanted != style {
            // SAFETY: as above; the previous value is not needed back.
            unsafe { SetWindowLongW(window, GWL_EXSTYLE, wanted) };
        }
        // SAFETY: `window` came from `EnumWindows`, and the three other values
        // are plain integers.
        unsafe { SetLayeredWindowAttributes(window, 0, alpha, LWA_ALPHA) != 0 }
    }
}

#[cfg(not(windows))]
mod imp {
    //! Every other platform: no fade, and no claim of one.

    /// See [`super::apply`]; false means "this platform does not fade the bar".
    pub(super) fn apply(_title: &str, _alpha: u8) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_percentage_becomes_the_alpha_lwa_alpha_takes() {
        // The two ends are exact, and the original's own 80 % is 204.
        assert_eq!(alpha_for(0), 0);
        assert_eq!(alpha_for(100), 255);
        assert_eq!(alpha_for(80), 204);
        assert_eq!(alpha_for(50), 128);
        // Above 100 is clamped, never 300.
        assert_eq!(alpha_for(200), 255);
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
            alpha_for(80),
            "inactive and fading: the stored level"
        );
    }

    #[test]
    fn the_percentage_is_monotonic() {
        // A slider must never look like it went backwards.
        let mut previous = 0;
        for percent in 0..=100_u8 {
            let alpha = alpha_for(percent);
            assert!(alpha >= previous, "{percent} % went down");
            previous = alpha;
        }
    }
}
