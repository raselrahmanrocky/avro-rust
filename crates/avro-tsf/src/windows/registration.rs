//! COM, TSF category and language-profile registration for the text service.
//!
//! Windows finds a text service through three registrations:
//!
//! 1. the COM class, below `Software\Classes\CLSID\{...}\InprocServer32`;
//! 2. the categories the text framework asks about when it looks for a
//!    keyboard TIP, below `SOFTWARE\Microsoft\CTF\TIP\{...}\Category`;
//! 3. the language profile, which only an elevated process can define. The
//!    installer registers the single `Avro Keyboard - Bangla` profile disabled;
//!    `tsf_lifecycle` enables it and adds its language-list tip while the app
//!    runs, then disables it and removes the tip on exit. Defining the profile
//!    at install time is what lets the unprivileged app toggle it without
//!    administrator elevation. Obsolete fixed and ANSI profiles from earlier
//!    releases are removed during registration.
//!
//! All registry writes go to `HKEY_LOCAL_MACHINE` when the process is elevated
//! and to `HKEY_CURRENT_USER` otherwise. Settings only offers a text service
//! whose machine-wide registration exists, so a normal installation runs
//! `regsvr32` once with administrator rights. The per-user fallback keeps the
//! COM class loadable and is also what a second, unprivileged registration
//! writes.
//!
//! The TSF category-manager and profile-manager APIs are called as well, so a
//! running text framework picks the service up immediately instead of at the
//! next sign-in.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
    RRF_RT_ANY, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegGetValueW,
    RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{KLF_NOTELLSHELL, LoadKeyboardLayoutW};
use windows::Win32::UI::TextServices::{
    CLSID_TF_CategoryMgr, CLSID_TF_InputProcessorProfiles, GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
    GUID_TFCAT_TIP_KEYBOARD, GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT, GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT, ITfCategoryMgr,
    ITfInputProcessorProfileMgr, ITfInputProcessorProfiles,
};
use windows::core::{Error, GUID, HRESULT, IUnknown, PCWSTR, Result, w};

use super::profiles::{LEGACY_PROFILES, PROFILES};
use super::{CLSID, CLSID_STRING};

const CLASS_DESCRIPTION: &str = "Avro Bengali";

/// The machine class hive, which is what Settings reads.
const MACHINE_CLASSES: &str = "SOFTWARE\\Classes";
/// The per-user class hive, used when the process is not elevated.
const USER_CLASSES: &str = "Software\\Classes";
/// The machine text-service hive.
const MACHINE_CTF: &str = "SOFTWARE\\Microsoft\\CTF";
/// The per-user text-service hive.
const USER_CTF: &str = "SOFTWARE\\Microsoft\\CTF";

/// The layout a profile substitutes; every text service offers one.
const US_LAYOUT: PCWSTR = w!("00000409");

/// The categories the text framework asks about when looking for a keyboard
/// text service. `GUID_TFCAT_TIP_KEYBOARD` is the one that matters; the
/// capabilities are what the service honours. Secure mode is deliberately not
/// claimed: the service does nothing on a secure desktop.
///
/// The display-attribute category is how a host finds the style of an open
/// composition: it enumerates the providers that claim it and asks each one
/// for the attribute the range names.
const CATEGORIES: [GUID; 5] = [
    GUID_TFCAT_TIP_KEYBOARD,
    GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
    GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT,
    GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
];

/// Keeps COM initialized for one registration call.
struct Com {
    owned: bool,
}

impl Com {
    fn init() -> Result<Self> {
        // SAFETY: no reserved pointer and a fixed apartment model are both
        // allowed by the contract.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.0 < 0 {
            // A host may already have initialized this thread. 0x80010106 is
            // RPC_E_CHANGED_MODE; the profile API works in either apartment.
            if hr.0 != 0x8001_0106u32 as i32 {
                return Err(hr.into());
            }
            return Ok(Self { owned: false });
        }
        Ok(Self { owned: true })
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: balanced with the successful CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn error_from_win32(status: WIN32_ERROR) -> Error {
    let code = (status.0 & 0xffff) as i32;
    Error::from_hresult(HRESULT(code | 0x8007_0000u32 as i32))
}

/// The hive a registration goes to.
#[derive(Clone, Copy)]
struct Hive {
    root: HKEY,
    classes: &'static str,
    ctf: &'static str,
}

impl Hive {
    fn machine() -> Self {
        Self {
            root: HKEY_LOCAL_MACHINE,
            classes: MACHINE_CLASSES,
            ctf: MACHINE_CTF,
        }
    }

    fn user() -> Self {
        Self {
            root: HKEY_CURRENT_USER,
            classes: USER_CLASSES,
            ctf: USER_CTF,
        }
    }

    /// The class key of this text service.
    fn class_path(&self) -> String {
        format!("{}\\CLSID\\{CLSID_STRING}", self.classes)
    }

    /// The text-service key of this class.
    fn tip_path(&self) -> String {
        format!("{}\\TIP\\{CLSID_STRING}", self.ctf)
    }

    /// The language-profile key of this class's default Bengali profile.
    #[cfg(test)]
    fn profile_path(&self) -> String {
        self.profile_path_for(super::LANGID, super::PROFILE_STRING)
    }

    /// The language-profile key for one registered profile.
    fn profile_path_for(&self, langid: u16, guid_string: &str) -> String {
        format!(
            "{}\\LanguageProfile\\0x{langid:08X}\\{guid_string}",
            self.tip_path()
        )
    }
}

/// Whether this process may write machine-wide registration.
fn machine_writable() -> bool {
    let mut key = HKEY::default();
    // SAFETY: the path is a constant below the machine hive.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Classes\\CLSID"),
            None,
            KEY_WRITE,
            &mut key,
        )
    };
    if status != ERROR_SUCCESS {
        return false;
    }
    // SAFETY: the key was opened above and is closed exactly once.
    unsafe {
        let _ = RegCloseKey(key);
    }
    true
}

fn registration_hive() -> Hive {
    if machine_writable() {
        Hive::machine()
    } else {
        Hive::user()
    }
}

/// Opens (creating when needed) a key below `hive`.
fn create_key(hive: HKEY, key_path: &str) -> Result<HKEY> {
    let key_path = wide(key_path);
    let mut key = HKEY::default();
    // SAFETY: the path is NUL terminated and the out pointer is valid.
    let status = unsafe {
        RegCreateKeyExW(
            hive,
            PCWSTR(key_path.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(error_from_win32(status));
    }
    Ok(key)
}

/// An unnamed (`None`) or named value, NUL terminated when present.
fn value_pointer(name: &[u16]) -> PCWSTR {
    if name.is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(name.as_ptr())
    }
}

fn value_name(name: Option<&str>) -> Vec<u16> {
    name.map_or_else(Vec::new, wide)
}

/// Writes one `REG_SZ` value, creating the key on the way.
fn write_string(hive: HKEY, key_path: &str, name: Option<&str>, value: &str) -> Result<()> {
    let key = create_key(hive, key_path)?;
    let mut data: Vec<u8> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
    data.extend_from_slice(&[0, 0]);
    let name = value_name(name);
    // SAFETY: key is open for writing and data is a NUL terminated UTF-16
    // string in its byte representation.
    let status = unsafe {
        RegSetValueExW(
            key,
            value_pointer(&name),
            None,
            REG_SZ,
            Some(data.as_slice()),
        )
    };
    // SAFETY: key came from RegCreateKeyExW and is closed exactly once.
    unsafe {
        let _ = RegCloseKey(key);
    };
    if status != ERROR_SUCCESS {
        return Err(error_from_win32(status));
    }
    Ok(())
}
fn delete_tree(hive: HKEY, key_path: &str) -> Result<()> {
    let key_path = wide(key_path);
    // SAFETY: the path is NUL terminated and names a key below the hive.
    let status = unsafe { RegDeleteTreeW(hive, PCWSTR(key_path.as_ptr())) };
    if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
        return Err(error_from_win32(status));
    }
    Ok(())
}

/// Removes one value from an existing key, if both the key and value exist.
fn delete_value(hive: HKEY, key_path: &str, name: &str) -> Result<()> {
    let key_path = wide(key_path);
    let name = value_name(Some(name));
    // Some protected CTF keys report access denied when a missing value is
    // deleted. Query the value through the root handle first so an
    // already-clean profile remains safe to register again.
    // SAFETY: the path and value name are NUL terminated.
    let present = unsafe {
        RegGetValueW(
            hive,
            PCWSTR(key_path.as_ptr()),
            value_pointer(&name),
            RRF_RT_ANY,
            None,
            None,
            None,
        )
    };
    if present == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if present != ERROR_SUCCESS && present != ERROR_MORE_DATA {
        return Err(error_from_win32(present));
    }
    let mut key = HKEY::default();
    // SAFETY: the path is NUL terminated and the out pointer is valid.
    let status =
        unsafe { RegOpenKeyExW(hive, PCWSTR(key_path.as_ptr()), None, KEY_WRITE, &mut key) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if status != ERROR_SUCCESS {
        return Err(error_from_win32(status));
    }
    // SAFETY: key is open for writing and the value name is NUL terminated.
    let status = unsafe { RegDeleteValueW(key, value_pointer(&name)) };
    // SAFETY: key came from RegOpenKeyExW and is closed exactly once.
    unsafe {
        let _ = RegCloseKey(key);
    }
    if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
        return Err(error_from_win32(status));
    }
    Ok(())
}

/// Removes the icon overrides an earlier installation may have left behind.
///
/// `RegisterProfile` does not replace an existing `IconFile` or `IconIndex`
/// when it is given an empty icon path. Leaving either value in place would
/// keep Windows drawing the old external icon instead of its built-in
/// Bengali indicator.
fn remove_stale_icon_values() -> Result<()> {
    // An unelevated fallback registration cannot change the machine hive.
    // Leave its old values for the next elevated installation instead of
    // failing registration with access denied.
    let hives: &[Hive] = if machine_writable() {
        &[Hive::machine(), Hive::user()]
    } else {
        &[Hive::user()]
    };
    for hive in hives {
        for profile in PROFILES {
            let key = hive.profile_path_for(profile.langid, profile.guid_string);
            delete_value(hive.root, &key, "IconFile")?;
            delete_value(hive.root, &key, "IconIndex")?;
        }
        for legacy in LEGACY_PROFILES {
            let key = hive.profile_path_for(legacy.langid, legacy.guid_string);
            delete_value(hive.root, &key, "IconFile")?;
            delete_value(hive.root, &key, "IconIndex")?;
        }
    }
    Ok(())
}

/// Removes obsolete profile definitions from both registry hives and the TSF
/// profile manager so only the single Bangla profile remains.
fn remove_legacy_profiles() {
    for hive in [Hive::machine(), Hive::user()] {
        for legacy in LEGACY_PROFILES {
            let key = hive.profile_path_for(legacy.langid, legacy.guid_string);
            let _ = delete_tree(hive.root, &key);
        }
    }
    if let Ok(manager) = profile_manager() {
        for legacy in LEGACY_PROFILES {
            // SAFETY: the pointers name constants in this module.
            unsafe {
                let _ = manager.UnregisterProfile(&CLSID, legacy.langid, &legacy.guid, 0);
            }
        }
    }
    if let Ok(api) = profiles() {
        for legacy in LEGACY_PROFILES {
            // SAFETY: the pointers name constants in this module.
            unsafe {
                let _ = api.RemoveLanguageProfile(&CLSID, legacy.langid, &legacy.guid);
            }
        }
    }
}

/// Any function in this DLL; its address names the module to the loader.
fn module_address() {}

fn module_path() -> Result<PathBuf> {
    let mut module = windows::Win32::Foundation::HMODULE::default();
    // SAFETY: the address is inside this module, so the loader can map it to
    // the module handle without incrementing the reference count. Registering
    // from inside regsvr32.exe makes GetModuleFileNameW(None, ..) useless: it
    // would name regsvr32 rather than this DLL.
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(module_address as *const u16),
            &mut module,
        )?;
    }
    let mut buffer = vec![0u16; 32768];
    // SAFETY: the buffer is writable for its whole length.
    let len = unsafe { GetModuleFileNameW(Some(module), &mut buffer) };
    if len == 0 || len as usize >= buffer.len() {
        return Err(Error::from_thread());
    }
    buffer.truncate(len as usize);
    Ok(PathBuf::from(String::from_utf16_lossy(&buffer)))
}

fn profiles() -> Result<ITfInputProcessorProfiles> {
    // SAFETY: the class id names the platform profile manager, and the
    // requested interface is an in-process COM interface.
    unsafe {
        CoCreateInstance(
            &CLSID_TF_InputProcessorProfiles,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    }
}

fn profile_manager() -> Result<ITfInputProcessorProfileMgr> {
    // SAFETY: as above; the manager is the same object under another interface.
    unsafe {
        CoCreateInstance(
            &CLSID_TF_InputProcessorProfiles,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    }
}

pub(super) fn category_manager() -> Result<ITfCategoryMgr> {
    // SAFETY: the class id names the platform category manager.
    unsafe {
        CoCreateInstance(
            &CLSID_TF_CategoryMgr,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    }
}

/// Writes the class and the category keys, the half of the registration the
/// framework cannot write for us.
fn write_keys(hive: Hive, dll: &Path) -> Result<()> {
    let class = hive.class_path();
    write_string(hive.root, &class, None, CLASS_DESCRIPTION)?;
    let server = format!("{class}\\InprocServer32");
    write_string(hive.root, &server, None, &dll.to_string_lossy())?;
    write_string(hive.root, &server, Some("ThreadingModel"), "Apartment")?;

    // The category keys are what the text framework reads at start-up. Each
    // entry is the category key holding the class, and the class key listing
    // the category; the input indicator ignores a class that has only one of
    // the two.
    let tip = hive.tip_path();
    for category in CATEGORIES {
        let name = category_string(&category);
        let entry = format!("{tip}\\Category\\Category\\{name}\\{CLSID_STRING}");
        create_key(hive.root, &entry).map(|key| {
            // SAFETY: key came from RegCreateKeyExW and is closed exactly once.
            unsafe {
                let _ = RegCloseKey(key);
            }
        })?;
        let item = format!("{tip}\\Category\\Item\\{CLSID_STRING}\\{name}");
        create_key(hive.root, &item).map(|key| {
            // SAFETY: key came from RegCreateKeyExW and is closed exactly once.
            unsafe {
                let _ = RegCloseKey(key);
            }
        })?;
    }

    Ok(())
}

/// The key name of a category, in the canonical brace form the framework
/// writes and reads.
fn category_string(category: &GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        category.data1,
        category.data2,
        category.data3,
        category.data4[0],
        category.data4[1],
        category.data4[2],
        category.data4[3],
        category.data4[4],
        category.data4[5],
        category.data4[6],
        category.data4[7],
    )
}

/// Defines the single Bangla profile disabled so the unprivileged host can
/// enable it and install its language-list tip per user.
fn register_profiles_disabled() {
    let icon: Vec<u16> = Vec::new();
    // SAFETY: the US layout is a system layout; the call only adds a
    // reference to it.
    let Ok(substitute) = (unsafe { LoadKeyboardLayoutW(US_LAYOUT, KLF_NOTELLSHELL) }) else {
        return;
    };
    let Ok(manager) = profile_manager() else {
        return;
    };
    let api = profiles().ok();
    for profile in PROFILES {
        let description: Vec<u16> = profile.description.encode_utf16().collect();
        // SAFETY: the class/profile ids and strings are live for the call; the
        // empty icon path selects Windows's built-in indicator.
        let _ = unsafe {
            manager.RegisterProfile(
                &CLSID,
                profile.langid,
                &profile.guid,
                &description,
                &icon,
                u32::MAX,
                substitute,
                0,
                false,
                0,
            )
        };
        if let Some(api) = api.as_ref() {
            // SAFETY: the profile identifiers are the exact registered tuple.
            let _ =
                unsafe { api.EnableLanguageProfile(&CLSID, profile.langid, &profile.guid, false) };
        }
    }
}

/// Writes the class, category and disabled profile registration and tells the
/// running text framework about it.
pub(super) fn register() -> Result<()> {
    let dll = module_path()?;
    let hive = registration_hive();
    let wrote_keys = write_keys(hive, &dll).is_ok();

    let Ok(_com) = Com::init() else {
        // The keys above are enough for the next session.
        if wrote_keys {
            return Ok(());
        }
        return Err(Error::from_hresult(windows::Win32::Foundation::E_FAIL));
    };

    if let Ok(categories) = category_manager() {
        for category in CATEGORIES {
            // SAFETY: every pointer names a constant in this module.
            unsafe {
                let _ = categories.RegisterCategory(&CLSID, &category, &CLSID);
            }
        }
    }

    match profiles() {
        Ok(profiles) => {
            // SAFETY: the class id names this module's in-process COM server.
            let registered = unsafe { profiles.Register(&CLSID) };
            if let Err(error) = registered {
                if !wrote_keys {
                    return Err(error);
                }
            }
        }
        Err(error) => {
            if !wrote_keys {
                return Err(error);
            }
        }
    }
    register_profiles_disabled();
    remove_legacy_profiles();
    remove_stale_icon_values()?;
    Ok(())
}

/// Removes the profile, the categories, the class and its keys.
pub(super) fn unregister() -> Result<()> {
    // Both hives are cleaned: an elevated install leaves machine keys behind
    // for an unprivileged removal, and the per-user fallback may hold a class
    // entry of its own.
    for hive in [Hive::machine(), Hive::user()] {
        let _ = delete_tree(hive.root, &hive.tip_path());
        let _ = delete_tree(hive.root, &hive.class_path());
    }
    if let Ok(_com) = Com::init() {
        if let Ok(manager) = profile_manager() {
            for profile in PROFILES {
                // SAFETY: the pointers name constants in this module.
                unsafe {
                    let _ = manager.UnregisterProfile(&CLSID, profile.langid, &profile.guid, 0);
                }
            }
            for legacy in LEGACY_PROFILES {
                // SAFETY: the pointers name constants in this module.
                unsafe {
                    let _ = manager.UnregisterProfile(&CLSID, legacy.langid, &legacy.guid, 0);
                }
            }
        }
        if let Ok(categories) = category_manager() {
            for category in CATEGORIES {
                // SAFETY: the pointers name constants in this module.
                unsafe {
                    let _ = categories.UnregisterCategory(&CLSID, &category, &CLSID);
                }
            }
        }
        if let Ok(profiles) = profiles() {
            for profile in PROFILES {
                // SAFETY: the pointers name constants in this module.
                unsafe {
                    let _ = profiles.RemoveLanguageProfile(&CLSID, profile.langid, &profile.guid);
                }
            }
            for legacy in LEGACY_PROFILES {
                // SAFETY: the pointers name constants in this module.
                unsafe {
                    let _ = profiles.RemoveLanguageProfile(&CLSID, legacy.langid, &legacy.guid);
                }
            }
            // SAFETY: the class id names this module's in-process COM server.
            unsafe {
                let _ = profiles.Unregister(&CLSID);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_names_use_the_canonical_braced_form() {
        assert_eq!(
            category_string(&CATEGORIES[0]),
            "{34745C63-B2F0-4784-8B67-5E12C8701A31}"
        );
        assert_eq!(
            category_string(&GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT),
            "{13A016DF-560B-46CD-947A-4C3AF1E0E35D}"
        );
    }

    #[test]
    fn an_existing_value_is_deleted_and_a_missing_one_is_ignored() {
        let key_path = "Software\\AvroRustTest\\IconCleanup";
        write_string(HKEY_CURRENT_USER, key_path, Some("IconFile"), "old.ico").unwrap();
        delete_value(HKEY_CURRENT_USER, key_path, "IconFile").unwrap();
        delete_value(HKEY_CURRENT_USER, key_path, "IconIndex").unwrap();
        let value = value_name(Some("IconFile"));
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\AvroRustTest\\IconCleanup"),
                value_pointer(&value),
                RRF_RT_ANY,
                None,
                None,
                None,
            )
        };
        assert_eq!(status, ERROR_FILE_NOT_FOUND);
        let _ = delete_tree(HKEY_CURRENT_USER, "Software\\AvroRustTest");
    }

    #[test]
    fn the_profile_key_names_the_bengali_language() {
        assert_eq!(
            Hive::machine().profile_path(),
            "SOFTWARE\\Microsoft\\CTF\\TIP\\{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}\\LanguageProfile\\0x00000845\\{A3E1D6B2-8C4F-4F0A-B7D2-1E9C6A5F3B21}"
        );
    }

    #[test]
    fn the_class_key_sits_in_the_hive_that_was_written() {
        assert_eq!(
            Hive::machine().class_path(),
            "SOFTWARE\\Classes\\CLSID\\{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}"
        );
        assert_eq!(
            Hive::user().class_path(),
            "Software\\Classes\\CLSID\\{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}"
        );
    }
}
