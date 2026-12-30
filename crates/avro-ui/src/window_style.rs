//! Win32 extended styles shared by every floating Avro surface.
//!
//! Slint's winit backend creates a taskbar-visible top-level window
//! (`WS_EX_APPWINDOW`) and can recreate that native window whenever a component
//! is shown again. The styles therefore belong in one place and have to be
//! applied to the native HWND *after* it exists, not merely requested in a
//! `.slint` file.
//!
//! Two helpers are provided because not every window may steal focus:
//!
//! * [`apply_floating_window_styles`] is for overlays that must never take
//!   keyboard focus from the foreground application: the Top Bar and the hook
//!   Candidate Card;
//! * [`apply_dialog_tool_window_styles`] is for interactive dialogs such as
//!   Settings and the read-only Layout Viewer. They remain activatable and can
//!   receive keyboard input, but are tool windows so they never get a taskbar
//!   button or an Alt+Tab entry.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos, WS_EX_APPWINDOW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

/// Applies the non-activating, topmost tool-window style to `hwnd`.
///
/// The function is idempotent. It adds `WS_EX_TOOLWINDOW`, `WS_EX_NOACTIVATE`
/// and `WS_EX_TOPMOST`, removes `WS_EX_APPWINDOW`, and moves the window into
/// the topmost z-order band without activating it. Call it whenever the native
/// window is created or recreated (for example after Slint recreates a hidden
/// window).
pub fn apply_floating_window_styles(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    // SAFETY: `hwnd` is a live top-level window. `GWL_EXSTYLE` is a valid
    // integer index; `GetWindowLongPtrW` does not take ownership.
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    let new_style = (ex_style
        | (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOPMOST.0) as isize)
        & !(WS_EX_APPWINDOW.0 as isize);
    // SAFETY: as above; the previous value is intentionally not restored.
    unsafe {
        let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_style);
        // The extended style does not itself move an existing window into the
        // topmost band. SWP_NOACTIVATE keeps focus in the foreground app.
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
        );
    }
}

/// Applies the taskbar-free, always-on-top style to an interactive dialog or viewer.
///
/// It adds `WS_EX_TOOLWINDOW` and `WS_EX_TOPMOST`, removes `WS_EX_APPWINDOW`,
/// and moves the window into the topmost band without activating it; the
/// presentation pipeline activates it afterwards when keyboard focus is wanted.
/// The window also becomes unowned in the taskbar/Alt+Tab sense: a tool window
/// with no owner is never listed there.
pub fn apply_dialog_tool_window_styles(hwnd: HWND) {
    if hwnd.0.is_null() {
        return;
    }
    // SAFETY: `hwnd` is a live top-level window and `GWL_EXSTYLE` is valid.
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    let new_style = (ex_style | (WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0) as isize)
        & !(WS_EX_APPWINDOW.0 as isize);
    // SAFETY: as above.
    unsafe {
        let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_style);
        // Let the shell re-read the style and enter the topmost band without
        // taking focus from the foreground app.
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
        );
    }
}

/// Applies the non-activating styles by raw handle, for the modules that still
/// speak `isize` HWNDs for their native Win32 code.
pub fn apply_floating_window_styles_raw(hwnd: isize) {
    apply_floating_window_styles(HWND(hwnd as *mut core::ffi::c_void));
}

/// Applies the dialog tool-window styles by raw handle.
pub fn apply_dialog_tool_window_styles_raw(hwnd: isize) {
    apply_dialog_tool_window_styles(HWND(hwnd as *mut core::ffi::c_void));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_null_window_is_ignored() {
        apply_floating_window_styles(HWND::default());
        apply_dialog_tool_window_styles(HWND::default());
        apply_floating_window_styles_raw(0);
        apply_dialog_tool_window_styles_raw(0);
    }
}
