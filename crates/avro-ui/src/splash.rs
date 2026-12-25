//! The startup splash window ("Show splash screen at startup").

// The generated window's properties are the `.slint` file's, not this crate's.
#![allow(missing_docs)]

use std::cell::RefCell;
use std::time::Duration;

use slint::ComponentHandle as _;

include!(concat!(env!("OUT_DIR"), "/splash.rs"));

/// How long the splash stays up before it hides itself.
const SPLASH_MS: u64 = 1500;

/// The native title `ui/splash.slint` gives the splash, used to find its HWND.
const SPLASH_TITLE: &str = "Avro Keyboard";

thread_local! {
    /// Keeps the window alive while the timer counts down.
    static ACTIVE: RefCell<Option<SplashWindow>> = const { RefCell::new(None) };
}

/// Shows the splash for a short moment and hides it again.
///
/// A failure to create the window is ignored: a missing splash must never keep
/// the bar from starting.
pub fn show() {
    let Ok(window) = SplashWindow::new() else {
        return;
    };
    // The splash is centered on the whole monitor, without the taskbar inset,
    // and shows without taking the keyboard focus from the app being started.
    let options = crate::window_presentation::WindowDisplayOptions {
        use_work_area: false,
        force_to_foreground: false,
        ..crate::window_presentation::WindowDisplayOptions::default()
    };
    // Ask for the centered position before the native window is created, so
    // the splash never appears at the backend's default spot; the window size
    // is known only after `show()`. The pipeline then waits for the window by
    // title, because it exists only once the event loop runs.
    let _ = window.show();
    crate::window_presentation::place_slint_window(window.window(), options);
    crate::window_presentation::present_avro_window_when_ready(SPLASH_TITLE, options);
    let weak = window.as_weak();
    ACTIVE.with(|slot| *slot.borrow_mut() = Some(window));
    slint::Timer::single_shot(Duration::from_millis(SPLASH_MS), move || {
        if let Some(window) = weak.upgrade() {
            let _ = window.hide();
        }
        ACTIVE.with(|slot| *slot.borrow_mut() = None);
        crate::memory::trim_process_memory();
    });
}
