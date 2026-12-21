//! Applies the Settings dialog's options to Windows where the option lives
//! outside a window: the "Start with Windows" Run entry and the input-language
//! switch the Locale/Language page controls.

use crate::settings_file::AvroSettingsState;

/// The registry value name the original uses under the `Run` key.
pub const RUN_VALUE: &str = "Avro Keyboard";

/// Applies the options that live outside the windows.
pub fn apply(options: &AvroSettingsState) {
    let _ = apply_start_with_windows(options.start_with_windows);
}

/// Writes or removes the `Run` entry for this executable.
///
/// Returns whether the registry change succeeded (or the entry was already
/// absent when switching it off).
pub fn apply_start_with_windows(enabled: bool) -> bool {
    imp::set_run_entry(enabled)
}

/// The keyboard layout id (KLID) for the dialog's Bangla locale index:
/// `0` India, `1` Bangladesh, `2` Assamese.
#[must_use]
pub fn bangla_klid(bangla_locale: i32) -> &'static str {
    match bangla_locale {
        0 => "00000449",
        2 => "0000044D",
        _ => "00000845",
    }
}

/// Switches the foreground window's input language when the option is on.
pub fn switch_input_locale(enabled: bool, bangla_locale: i32, bangla: bool) -> bool {
    if !enabled {
        return false;
    }
    imp::switch_layout(bangla_klid(bangla_locale), bangla)
}

#[cfg(windows)]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicIsize, Ordering};

    use super::RUN_VALUE;

    const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const KEY_SET_VALUE: u32 = 0x0002;
    const REG_SZ: u32 = 1;
    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

    const WM_INPUTLANGCHANGEREQUEST: u32 = 0x0050;
    const KLF_ACTIVATE: u32 = 0x0001;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegOpenKeyExW(
            key: isize,
            subkey: *const u16,
            options: u32,
            sam: u32,
            result: *mut isize,
        ) -> i32;
        fn RegSetValueExW(
            key: isize,
            value: *const u16,
            reserved: u32,
            kind: u32,
            data: *const u8,
            size: u32,
        ) -> i32;
        fn RegDeleteValueW(key: isize, value: *const u16) -> i32;
        fn RegCloseKey(key: isize) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn LoadKeyboardLayoutW(id: *const u16, flags: u32) -> isize;
        fn GetKeyboardLayout(thread: u32) -> isize;
        fn GetForegroundWindow() -> isize;
        fn PostMessageW(window: isize, message: u32, wparam: usize, lparam: isize) -> i32;
    }

    static PREVIOUS_LAYOUT: AtomicIsize = AtomicIsize::new(0);

    fn wide(text: &str) -> Vec<u16> {
        OsStr::new(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub(super) fn set_run_entry(enabled: bool) -> bool {
        let key = wide(RUN_KEY);
        let value = wide(RUN_VALUE);
        let mut handle: isize = 0;
        // SAFETY: `key` is NUL-terminated and `handle` is a live out-pointer.
        let opened =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_SET_VALUE, &raw mut handle) };
        if opened != 0 {
            return false;
        }
        let ok = if enabled {
            let Ok(exe) = std::env::current_exe() else {
                // SAFETY: `handle` came from `RegOpenKeyExW`.
                unsafe { RegCloseKey(handle) };
                return false;
            };
            let path_text = exe.as_os_str().to_string_lossy().into_owned();
            let path = wide(&path_text);
            let bytes = (path.len() - 1) * 2;
            // SAFETY: `value` is NUL-terminated and `path` lives for the call.
            unsafe {
                RegSetValueExW(
                    handle,
                    value.as_ptr(),
                    0,
                    REG_SZ,
                    path.as_ptr().cast::<u8>(),
                    u32::try_from(bytes).unwrap_or(u32::MAX),
                ) == 0
            }
        } else {
            // SAFETY: `value` is NUL-terminated. ERROR_FILE_NOT_FOUND (2) means
            // the entry is already gone, which is the wanted state.
            let result = unsafe { RegDeleteValueW(handle, value.as_ptr()) };
            result == 0 || result == 2
        };
        // SAFETY: `handle` came from `RegOpenKeyExW`.
        unsafe { RegCloseKey(handle) };
        ok
    }

    pub(super) fn switch_layout(klid: &str, bangla: bool) -> bool {
        let target = if bangla {
            let id = wide(klid);
            // SAFETY: `id` is NUL-terminated.
            let hkl = unsafe { LoadKeyboardLayoutW(id.as_ptr(), KLF_ACTIVATE) };
            if hkl == 0 {
                return false;
            }
            // SAFETY: `GetKeyboardLayout(0)` reads the calling thread's layout.
            let current = unsafe { GetKeyboardLayout(0) };
            if current != 0 && current != hkl {
                PREVIOUS_LAYOUT.store(current, Ordering::Release);
            }
            hkl
        } else {
            let previous = PREVIOUS_LAYOUT.swap(0, Ordering::AcqRel);
            if previous != 0 {
                previous
            } else {
                let id = wide("00000409");
                // SAFETY: `id` is NUL-terminated.
                unsafe { LoadKeyboardLayoutW(id.as_ptr(), KLF_ACTIVATE) }
            }
        };
        if target == 0 {
            return false;
        }
        // SAFETY: `GetForegroundWindow` has no preconditions.
        let foreground = unsafe { GetForegroundWindow() };
        if foreground == 0 {
            return false;
        }
        // SAFETY: the handles are plain integers for this window message.
        unsafe { PostMessageW(foreground, WM_INPUTLANGCHANGEREQUEST, 0, target) != 0 }
    }
}

#[cfg(not(windows))]
mod imp {
    pub(super) fn set_run_entry(_enabled: bool) -> bool {
        false
    }

    pub(super) fn switch_layout(_klid: &str, _bangla: bool) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bangla_locales_map_to_their_windows_layout_ids() {
        assert_eq!(bangla_klid(0), "00000449");
        assert_eq!(bangla_klid(1), "00000845");
        assert_eq!(bangla_klid(2), "0000044D");
        assert_eq!(bangla_klid(99), "00000845");
    }

    #[test]
    fn the_switch_is_off_when_the_option_is_off() {
        assert!(!switch_input_locale(false, 1, true));
    }
}
