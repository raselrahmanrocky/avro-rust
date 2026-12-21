//! Fade-in of a window when it is opened.
//!
//! The Top Bar's own opacity fade steps the layered-window alpha by 50 every
//! 50 ms (`uTopBar.TransparencyTimerTimer`). The Settings dialog opens with the
//! same step and interval, from transparent to opaque, so a window never pops
//! onto the screen abruptly.
//!
//! Off Windows there is no layered-window alpha, so showing a window stays a
//! plain show.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// The pause between two alpha steps, matching the Top Bar's fade.
const FADE_STEP_INTERVAL: Duration = Duration::from_millis(50);

/// One step of the fade: move `current` toward `target` by 50 alpha, clamped.
fn next_alpha(current: u8, target: u8) -> u8 {
    if current < target {
        current.saturating_add(50).min(target)
    } else if current > target {
        current.saturating_sub(50).max(target)
    } else {
        current
    }
}

thread_local! {
    /// The fade in progress, kept alive until its last step has run.
    static ACTIVE: RefCell<Option<(Rc<Cell<u8>>, Rc<slint::Timer>)>> = const { RefCell::new(None) };
}

/// Shows a window and fades it in when it was not visible before.
///
/// `title` is the native window title, which is how the window is found.
/// `show` is the call that displays the window. If the window was already
/// visible, `show` runs without a fade.
///
/// # Errors
///
/// Returns the error from `show`.
pub fn show_fading_in(
    title: &'static str,
    show: impl FnOnce() -> Result<(), slint::PlatformError>,
) -> Result<(), slint::PlatformError> {
    imp::prepare(title);
    let result = show();
    if result.is_ok() {
        imp::start(title);
    }
    result
}

#[cfg(windows)]
mod imp {
    //! The Win32 half: make the native window layered and step its alpha.

    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use super::{ACTIVE, FADE_STEP_INTERVAL, next_alpha};

    /// `LWA_ALPHA`: use the alpha byte rather than a colour key.
    const LWA_ALPHA: u32 = 0x2;
    /// `GWL_EXSTYLE`: which style word the extended flags live in.
    const GWL_EXSTYLE: i32 = -20;
    /// `WS_EX_LAYERED`: the bit a window needs before it can have an alpha.
    const WS_EX_LAYERED: i32 = 0x0008_0000;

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
        fn GetWindowTextW(window: isize, buffer: *mut u16, length: i32) -> i32;
        fn GetWindowLongW(window: isize, index: i32) -> i32;
        fn SetWindowLongW(window: isize, index: i32, value: i32) -> i32;
        fn SetLayeredWindowAttributes(window: isize, key: u32, alpha: u8, flags: u32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
    }

    /// The callback `EnumWindows` drives: keep the first window of our process
    /// whose title matches.
    ///
    /// # Safety
    ///
    /// `parameter` must point at the live `Search` that was passed in.
    unsafe extern "system" fn visit(window: isize, parameter: isize) -> i32 {
        // SAFETY: the caller passes a live `&mut Search` for this call only.
        let search = unsafe { &mut *(parameter as *mut Search<'_>) };
        let mut pid = 0_u32;
        // SAFETY: a valid window handle and a live out-pointer.
        unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
        if pid != search.pid {
            return 1;
        }
        let mut buffer = [0_u16; 256];
        // SAFETY: the buffer is 256 wide and the length passed is its width.
        let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), 256) };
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

    /// Finds this process's window with `title`, visible or hidden.
    fn find(title: &str) -> Option<isize> {
        // SAFETY: `GetCurrentProcessId` has no preconditions.
        let pid = unsafe { GetCurrentProcessId() };
        let mut search = Search {
            pid,
            title,
            found: 0,
        };
        // SAFETY: the callback and the `Search` it receives live for the call.
        unsafe { EnumWindows(Some(visit), (&raw mut search) as isize) };
        (search.found != 0).then_some(search.found)
    }

    /// Makes the window layered (if it is not already) and sets its alpha.
    fn apply(title: &str, alpha: u8) -> bool {
        let Some(window) = find(title) else {
            return false;
        };
        // SAFETY: `window` came from `EnumWindows`; the index and value are
        // plain integers.
        let style = unsafe { GetWindowLongW(window, GWL_EXSTYLE) };
        if style & WS_EX_LAYERED == 0 {
            // SAFETY: as above; the previous value is not needed back.
            unsafe { SetWindowLongW(window, GWL_EXSTYLE, style | WS_EX_LAYERED) };
        }
        // SAFETY: `window` is a live handle, and the other values are integers.
        unsafe { SetLayeredWindowAttributes(window, 0, alpha, LWA_ALPHA) != 0 }
    }

    /// Starts the window transparent before it is shown, when its native
    /// window already exists (a dialog that was shown and hidden before).
    pub(super) fn prepare(title: &str) {
        let _ = apply(title, 0);
    }

    /// Starts the fade from transparent to opaque with the Top Bar's steps.
    pub(super) fn start(title: &'static str) {
        let _ = apply(title, 0);
        let alpha = Rc::new(Cell::new(0_u8));
        let timer = Rc::new(slint::Timer::default());
        let weak = Rc::downgrade(&timer);
        let step_alpha = Rc::clone(&alpha);
        timer.start(
            slint::TimerMode::Repeated,
            FADE_STEP_INTERVAL,
            move || {
                let next = next_alpha(step_alpha.get(), 255);
                step_alpha.set(next);
                let _ = apply(title, next);
                if next == 255 {
                    if let Some(timer) = weak.upgrade() {
                        timer.stop();
                    }
                    // Drop the timer after its callback has returned.
                    let mine = Rc::clone(&step_alpha);
                    slint::Timer::single_shot(Duration::ZERO, move || {
                        ACTIVE.with(|slot| {
                            let mut slot = slot.borrow_mut();
                            if slot
                                .as_ref()
                                .is_some_and(|(alpha, _)| Rc::ptr_eq(alpha, &mine))
                            {
                                slot.take();
                            }
                        });
                    });
                }
            },
        );
        ACTIVE.with(|slot| *slot.borrow_mut() = Some((alpha, timer)));
    }
}

#[cfg(not(windows))]
mod imp {
    //! Every other platform: no layered alpha, so the window just appears.

    pub(super) fn prepare(_title: &str) {}

    pub(super) fn start(_title: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fade_steps_by_fifty_alpha_to_opaque() {
        let mut alpha = 0_u8;
        let mut steps = Vec::new();
        while alpha < 255 {
            alpha = next_alpha(alpha, 255);
            steps.push(alpha);
        }
        assert_eq!(steps, vec![50, 100, 150, 200, 250, 255]);
        assert_eq!(FADE_STEP_INTERVAL.as_millis(), 50);
    }
}
