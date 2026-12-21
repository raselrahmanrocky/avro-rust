//! A minimal system tray icon, so "Minimize to the System Tray", "Jump to
//! system tray" and "At startup, run as System tray icon" work.
//!
//! On Windows the icon is a hidden window that owns a `Shell_NotifyIconW`
//! entry. Double-clicking it shows the Top Bar; right-clicking opens a small
//! menu with "Show Top Bar" and "Exit". Off Windows [`install`] answers `None`
//! and the bar keeps working without a tray.

use std::cell::RefCell;

// The tray's callbacks. They run on the UI thread, inside the window procedure
// the message loop already pumps.
thread_local! {
    static ON_SHOW: RefCell<Option<Box<dyn Fn()>>> = RefCell::new(None);
    static ON_EXIT: RefCell<Option<Box<dyn Fn()>>> = RefCell::new(None);
}

/// Installs the tray icon and keeps it until the returned value is dropped.
///
/// Returns `None` when the platform has no tray or the icon cannot be added.
#[must_use]
pub fn install<FShow, FExit>(on_show: FShow, on_exit: FExit) -> Option<Tray>
where
    FShow: Fn() + 'static,
    FExit: Fn() + 'static,
{
    imp::install(Box::new(on_show), Box::new(on_exit))
}

/// Calls the "show the bar" callback, if a tray is installed.
fn call_show() {
    ON_SHOW.with(|callback| {
        if let Some(callback) = callback.borrow().as_ref() {
            callback();
        }
    });
}

/// Calls the "exit" callback, if a tray is installed.
fn call_exit() {
    ON_EXIT.with(|callback| {
        if let Some(callback) = callback.borrow().as_ref() {
            callback();
        }
    });
}

#[cfg(windows)]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    use super::{ON_EXIT, ON_SHOW, call_exit, call_show};

    const WM_APP: u32 = 0x8000;
    const TRAY_MESSAGE: u32 = WM_APP + 1;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_CONTEXTMENU: u32 = 0x007B;
    const WM_NULL: u32 = 0x0000;

    const NIM_ADD: u32 = 0;
    const NIM_DELETE: u32 = 2;
    const NIF_MESSAGE: u32 = 0x01;
    const NIF_ICON: u32 = 0x02;
    const NIF_TIP: u32 = 0x04;
    const IDI_APPLICATION: usize = 32512;

    const MF_STRING: u32 = 0x0000;
    const MF_SEPARATOR: u32 = 0x0800;
    const TPM_RIGHTBUTTON: u32 = 0x0002;
    const TPM_RETURNCMD: u32 = 0x0100;

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct WndClassW {
        style: u32,
        wnd_proc: Option<unsafe extern "system" fn(isize, u32, usize, isize) -> isize>,
        cls_extra: i32,
        wnd_extra: i32,
        instance: isize,
        icon: isize,
        cursor: isize,
        background: isize,
        menu_name: *const u16,
        class_name: *const u16,
    }

    #[repr(C)]
    struct NotifyIconDataW {
        size: u32,
        window: isize,
        id: u32,
        flags: u32,
        callback_message: u32,
        icon: isize,
        tip: [u16; 128],
        state: u32,
        state_mask: u32,
        info: [u16; 256],
        version: u32,
        info_title: [u16; 64],
        info_flags: u32,
        guid: [u8; 16],
        balloon_icon: isize,
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconDataW) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterClassW(class: *const WndClassW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            parent: isize,
            menu: isize,
            instance: isize,
            parameter: *mut core::ffi::c_void,
        ) -> isize;
        fn DefWindowProcW(window: isize, message: u32, wparam: usize, lparam: isize) -> isize;
        fn DestroyWindow(window: isize) -> i32;
        fn LoadIconW(instance: isize, name: *const u16) -> isize;
        fn GetCursorPos(point: *mut Point) -> i32;
        fn CreatePopupMenu() -> isize;
        fn AppendMenuW(menu: isize, flags: u32, id: usize, text: *const u16) -> i32;
        fn DestroyMenu(menu: isize) -> i32;
        fn TrackPopupMenu(
            menu: isize,
            flags: u32,
            x: i32,
            y: i32,
            reserved: i32,
            window: isize,
            rect: *const core::ffi::c_void,
        ) -> i32;
        fn SetForegroundWindow(window: isize) -> i32;
        fn PostMessageW(window: isize, message: u32, wparam: usize, lparam: isize) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> isize;
    }

    fn wide(text: &str) -> Vec<u16> {
        OsStr::new(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// Shows the tray's two-item context menu at the pointer.
    fn show_menu(window: isize) {
        let menu = unsafe { CreatePopupMenu() };
        if menu == 0 {
            return;
        }
        let show = wide("Show Top Bar");
        let exit = wide("Exit");
        unsafe {
            AppendMenuW(menu, MF_STRING, 1, show.as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
            AppendMenuW(menu, MF_STRING, 2, exit.as_ptr());
            let mut point = Point { x: 0, y: 0 };
            GetCursorPos(&raw mut point);
            SetForegroundWindow(window);
            let command = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD,
                point.x,
                point.y,
                0,
                window,
                ptr::null(),
            );
            PostMessageW(window, WM_NULL, 0, 0);
            DestroyMenu(menu);
            match command {
                1 => call_show(),
                2 => call_exit(),
                _ => {}
            }
        }
    }

    unsafe extern "system" fn window_proc(
        window: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        if message == TRAY_MESSAGE {
            match (lparam as u32) & 0xFFFF {
                WM_LBUTTONDBLCLK => call_show(),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(window),
                _ => {}
            }
            return 0;
        }
        // SAFETY: forwarding an unhandled message to the default procedure.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    /// The live tray icon and the hidden window that receives its messages.
    pub struct Tray {
        window: isize,
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            let mut data = empty_icon_data(self.window);
            // SAFETY: `data` is a live zeroed structure with our window.
            unsafe { Shell_NotifyIconW(NIM_DELETE, &raw mut data) };
            // SAFETY: `window` was created by `CreateWindowExW`.
            unsafe { DestroyWindow(self.window) };
            ON_SHOW.with(|callback| *callback.borrow_mut() = None);
            ON_EXIT.with(|callback| *callback.borrow_mut() = None);
        }
    }

    fn empty_icon_data(window: isize) -> NotifyIconDataW {
        NotifyIconDataW {
            size: u32::try_from(std::mem::size_of::<NotifyIconDataW>()).unwrap_or(0),
            window,
            id: 1,
            flags: 0,
            callback_message: 0,
            icon: 0,
            tip: [0; 128],
            state: 0,
            state_mask: 0,
            info: [0; 256],
            version: 0,
            info_title: [0; 64],
            info_flags: 0,
            guid: [0; 16],
            balloon_icon: 0,
        }
    }

    pub(super) fn install(
        on_show: Box<dyn Fn()>,
        on_exit: Box<dyn Fn()>,
    ) -> Option<super::Tray> {
        ON_SHOW.with(|callback| *callback.borrow_mut() = Some(on_show));
        ON_EXIT.with(|callback| *callback.borrow_mut() = Some(on_exit));

        let class_name = wide("AvroTrayWindow");
        let window_name = wide("Avro Keyboard Tray");
        // SAFETY: `GetModuleHandleW(null)` asks for this executable's module.
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        let class = WndClassW {
            style: 0,
            wnd_proc: Some(window_proc),
            cls_extra: 0,
            wnd_extra: 0,
            instance,
            icon: 0,
            cursor: 0,
            background: 0,
            menu_name: ptr::null(),
            class_name: class_name.as_ptr(),
        };
        // SAFETY: `class` and its string live for the call.
        unsafe { RegisterClassW(&raw const class) };
        // SAFETY: the class is registered or already exists from a prior run.
        let window = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                window_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                instance,
                ptr::null_mut(),
            )
        };
        if window == 0 {
            ON_SHOW.with(|callback| *callback.borrow_mut() = None);
            ON_EXIT.with(|callback| *callback.borrow_mut() = None);
            return None;
        }
        // SAFETY: the stock application icon is always available.
        let icon = unsafe { LoadIconW(0, IDI_APPLICATION as *const u16) };
        let mut data = empty_icon_data(window);
        data.flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.callback_message = TRAY_MESSAGE;
        data.icon = icon;
        for (slot, unit) in data.tip.iter_mut().zip("Avro Keyboard".encode_utf16()) {
            *slot = unit;
        }
        // SAFETY: `data` is a live, fully initialised structure.
        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &raw mut data) };
        if added == 0 {
            // SAFETY: `window` was created by `CreateWindowExW`.
            unsafe { DestroyWindow(window) };
            ON_SHOW.with(|callback| *callback.borrow_mut() = None);
            ON_EXIT.with(|callback| *callback.borrow_mut() = None);
            return None;
        }
        Some(super::Tray {
            _inner: Tray { window },
        })
    }
}

#[cfg(not(windows))]
mod imp {
    pub struct Tray;

    pub(super) fn install(
        _on_show: Box<dyn Fn()>,
        _on_exit: Box<dyn Fn()>,
    ) -> Option<super::Tray> {
        None
    }
}

/// The tray icon; dropping it removes the icon.
pub struct Tray {
    _inner: imp::Tray,
}
