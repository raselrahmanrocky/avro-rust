//! Dynamic access to `input.dll!InstallLayoutOrTip`.
//!
//! TSF's profile manager registers the keyboard profile itself, but the user's
//! language list (the entries the Language Bar and Win+Space show) is owned by
//! `input.dll`. Keyman-style user-mode profiles pair both APIs: a profile is
//! registered with `ITfInputProcessorProfileMgr::RegisterProfile` and its
//! language-list entry is installed with `InstallLayoutOrTip`.
//!
//! The function is resolved at runtime so the binary still starts on a Windows
//! installation where `input.dll` is unavailable; every helper then reports
//! failure instead of preventing the app from loading.

/// Remove a layout or text-service profile from the language list.
pub const ILOT_UNINSTALL: u32 = 0x1;
/// Install a layout or profile without applying it to the current session.
pub const ILOT_NOAPPLYTOCURRENTSESSION: u32 = 0x4;

/// Formats a text-service profile id as `InstallLayoutOrTip` expects it:
/// `"{langid:04X}:{clsid}{guid}"`, with the CLSID and profile GUID already in
/// brace form, for example
/// `0845:{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}{A3E1D6B2-8C4F-4F0A-B7D2-1E9C6A5F3B21}`.
#[must_use]
pub fn format_tip_id(langid: u16, clsid: &str, guid: &str) -> String {
    format!("{langid:04X}:{clsid}{guid}")
}

/// Adds a TIP or keyboard layout id to the current user's language list.
#[must_use]
pub fn install_layout_or_tip(tip_id: &str) -> bool {
    imp::call(tip_id, 0)
}

/// Removes a TIP or keyboard layout id from the current user's language list.
#[must_use]
pub fn uninstall_layout_or_tip(tip_id: &str) -> bool {
    imp::call(tip_id, ILOT_UNINSTALL)
}

/// Calls `InstallLayoutOrTip` with explicit flags.
#[must_use]
pub fn install_layout_or_tip_with_flags(tip_id: &str, flags: u32) -> bool {
    imp::call(tip_id, flags)
}

#[cfg(windows)]
mod imp {
    use std::sync::OnceLock;

    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::core::{s, w};

    type InstallLayoutOrTipFn = unsafe extern "system" fn(*const u16, u32) -> i32;

    static INSTALL_LAYOUT_OR_TIP: OnceLock<Option<InstallLayoutOrTipFn>> = OnceLock::new();

    fn resolve() -> Option<InstallLayoutOrTipFn> {
        let module = unsafe { LoadLibraryW(w!("input.dll")) }.ok()?;
        // SAFETY: `input.dll` is loaded for the rest of the process; the
        // exported symbol has the documented BOOL CALLBACK(LPCWSTR, DWORD)
        // signature.
        let address = unsafe { GetProcAddress(module, s!("InstallLayoutOrTip")) }?;
        // SAFETY: the loader returned a non-null function pointer for a symbol
        // whose signature is fixed by the Windows SDK.
        let function = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, InstallLayoutOrTipFn>(
                address,
            )
        };
        // The module handle is intentionally not freed: keeping input.dll
        // mapped is what keeps `function` valid for the process lifetime.
        Some(function)
    }

    fn api() -> Option<InstallLayoutOrTipFn> {
        *INSTALL_LAYOUT_OR_TIP.get_or_init(resolve)
    }

    pub(super) fn call(tip_id: &str, flags: u32) -> bool {
        let Some(function) = api() else {
            return false;
        };
        let wide: Vec<u16> = tip_id.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is NUL-terminated and lives for the whole call; the
        // flags are plain values checked by the API.
        unsafe { function(wide.as_ptr(), flags) != 0 }
    }
}

#[cfg(not(windows))]
mod imp {
    pub(super) fn call(_tip_id: &str, _flags: u32) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLSID: &str = "{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}";
    const PHONETIC: &str = "{A3E1D6B2-8C4F-4F0A-B7D2-1E9C6A5F3B21}";
    const FIXED: &str = "{B4F2E7C3-9D50-4A1B-8C6E-2F0D7B6A4C32}";
    const ANSI: &str = "{C5A3F8D4-AE61-4B2C-9D7F-3A1E8C7B5D43}";

    #[test]
    fn tip_ids_use_the_language_hex_prefix_and_braced_guids() {
        assert_eq!(
            format_tip_id(0x0845, CLSID, PHONETIC),
            "0845:{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}{A3E1D6B2-8C4F-4F0A-B7D2-1E9C6A5F3B21}"
        );
        assert_eq!(
            format_tip_id(0x0845, CLSID, FIXED),
            "0845:{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}{B4F2E7C3-9D50-4A1B-8C6E-2F0D7B6A4C32}"
        );
        assert_eq!(
            format_tip_id(0x0409, CLSID, ANSI),
            "0409:{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}{C5A3F8D4-AE61-4B2C-9D7F-3A1E8C7B5D43}"
        );
        assert_eq!(
            format_tip_id(0x0045, "{CLSID}", "{GUID}"),
            "0045:{CLSID}{GUID}"
        );
    }

    #[test]
    fn flags_match_the_windows_sdk() {
        assert_eq!(ILOT_UNINSTALL, 0x0000_0001);
        assert_eq!(ILOT_NOAPPLYTOCURRENTSESSION, 0x0000_0004);
    }

    #[test]
    fn failure_is_reported_when_the_dll_is_absent() {
        #[cfg(not(windows))]
        assert!(!install_layout_or_tip("0845:{CLSID}{GUID}"));
    }
}
