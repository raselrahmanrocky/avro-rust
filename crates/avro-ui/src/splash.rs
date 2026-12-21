//! The startup splash window ("Show splash screen at startup").

// The generated window's properties are the `.slint` file's, not this crate's.
#![allow(missing_docs)]

use std::cell::RefCell;
use std::time::Duration;

use slint::ComponentHandle as _;

include!(concat!(env!("OUT_DIR"), "/splash.rs"));

/// How long the splash stays up before it hides itself.
const SPLASH_MS: u64 = 1500;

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
    let _ = window.show();
    let weak = window.as_weak();
    ACTIVE.with(|slot| *slot.borrow_mut() = Some(window));
    slint::Timer::single_shot(Duration::from_millis(SPLASH_MS), move || {
        if let Some(window) = weak.upgrade() {
            let _ = window.hide();
        }
        ACTIVE.with(|slot| *slot.borrow_mut() = None);
    });
}
