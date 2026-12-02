//! COM, TSF category and language-profile registration for the text service.
//!
//! Windows finds a text service through three registrations:
//!
//! 1. the COM class, below `Software\Classes\CLSID\{...}\InprocServer32`;
//! 2. the categories the text framework asks about when it looks for a
//!    keyboard TIP, below `SOFTWARE\Microsoft\CTF\TIP\{...}\Category`;
//! 3. the language profile below `...\LanguageProfile\0x0845\{...}`, whose
//!    `Enable` value is what the Windows input indicator reads.
//!
//! All three go to `HKEY_LOCAL_MACHINE` when the process is elevated and to
//! `HKEY_CURRENT_USER` otherwise. Settings only offers a text service whose
//! machine-wide registration exists, so a normal installation runs
//! `regsvr32` once with administrator rights. The per-user fallback keeps the
//! COM class loadable and is also what a second, unprivileged registration
//! writes.
//!
//! The TSF profile-manager and category-manager APIs are called as well, so a
//! running text framework picks the profile up immediately instead of at the
//! next sign-in. Writing the keys first means a machine where the API refuses
//! still gets a usable profile after the next session.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE,
    REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegSetValueExW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{KLF_NOTELLSHELL, LoadKeyboardLayoutW};
use windows::Win32::UI::TextServices::{
    CLSID_TF_CategoryMgr, CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD,
    GUID_TFCAT_TIPCAP_COMLESS, GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT, GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT, ITfCategoryMgr,
    ITfInputProcessorProfileMgr, ITfInputProcessorProfiles,
};
use windows::core::{Error, GUID, HRESULT, IUnknown, PCWSTR, Result, w};

use super::{CLSID, CLSID_STRING, LANGID, PROFILE};

const CLASS_DESCRIPTION: &str = "Avro Bengali";
const PROFILE_DESCRIPTION: &str = "Avro Bengali (Avro Phonetic)";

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
const CATEGORIES: [GUID; 5] = [
    GUID_TFCAT_TIP_KEYBOARD,
    GUID_TFCAT_TIPCAP_COMLESS,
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

    /// The profile key the input indicator reads.
    fn profile_path(&self) -> String {
        format!(
            "{}\\LanguageProfile\\0x{LANGID:08X}\\{PROFILE:?}",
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

/// Writes one `REG_DWORD` value, creating the key on the way.
fn write_dword(hive: HKEY, key_path: &str, name: Option<&str>, value: u32) -> Result<()> {
    let key = create_key(hive, key_path)?;
    let data = value.to_le_bytes();
    let name = value_name(name);
    // SAFETY: key is open for writing and the data is exactly one DWORD.
    let status = unsafe { RegSetValueExW(key, value_pointer(&name), None, REG_DWORD, Some(&data)) };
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

/// Any function in this DLL; its address names the module to the loader.
fn module_address() {}

fn module_path() -> Result<String> {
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
    Ok(String::from_utf16_lossy(&buffer))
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

fn category_manager() -> Result<ITfCategoryMgr> {
    // SAFETY: the class id names the platform category manager.
    unsafe {
        CoCreateInstance(
            &CLSID_TF_CategoryMgr,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    }
}

/// Writes the class registration, the categories and the profile key.
fn write_keys(hive: Hive, dll: &str) -> Result<()> {
    let class = hive.class_path();
    write_string(hive.root, &class, None, CLASS_DESCRIPTION)?;
    let server = format!("{class}\\InprocServer32");
    write_string(hive.root, &server, None, dll)?;
    write_string(hive.root, &server, Some("ThreadingModel"), "Apartment")?;

    // The category keys are what the text framework reads at start-up. Each
    // entry is the category key holding the class, and the class key listing
    // the category; the input indicator ignores a class that has only one of
    // the two.
    let tip = hive.tip_path();
    for category in CATEGORIES {
        let name = format!("{category:?}");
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

    let profile = hive.profile_path();
    write_string(hive.root, &profile, None, PROFILE_DESCRIPTION)?;
    write_string(
        hive.root,
        &profile,
        Some("Description"),
        PROFILE_DESCRIPTION,
    )?;
    // The layout the profile replaces while it is active, in the
    // `0xKKKKLLLL` form the input indicator writes.
    write_string(hive.root, &profile, Some("SubstituteLayout"), "0x04090409")?;
    write_dword(hive.root, &profile, Some("Enable"), 1)?;
    write_dword(hive.root, &profile, Some("HiddenInSettingUI"), 0)?;
    write_dword(hive.root, &profile, Some("SubItemInSettingUI"), 0)?;
    Ok(())
}

/// Writes everything and tells the running text framework about it.
pub(super) fn register() -> Result<()> {
    let dll = module_path()?;
    let hive = registration_hive();
    write_keys(hive, &dll)?;

    let Ok(_com) = Com::init() else {
        // The keys above are enough for the next session.
        return Ok(());
    };

    if let Ok(categories) = category_manager() {
        for category in CATEGORIES {
            // SAFETY: every pointer names a constant in this module.
            unsafe {
                let _ = categories.RegisterCategory(&CLSID, &category, &CLSID);
            }
        }
    }

    let description: Vec<u16> = PROFILE_DESCRIPTION.encode_utf16().collect();
    let icon: Vec<u16> = dll.encode_utf16().collect();
    // SAFETY: the US layout is a system layout; the call only adds a
    // reference to it.
    let substitute = unsafe { LoadKeyboardLayoutW(US_LAYOUT, KLF_NOTELLSHELL) }.ok();
    if let (Ok(manager), Some(substitute)) = (profile_manager(), substitute) {
        // SAFETY: the pointers name constants in this module and the slices
        // stay alive for the call. `-1` selects the default icon of the DLL.
        unsafe {
            let _ = manager.RegisterProfile(
                &CLSID,
                LANGID,
                &PROFILE,
                &description,
                &icon,
                u32::MAX,
                substitute,
                0,
                true,
                0,
            );
        }
    }

    if let Ok(profiles) = profiles() {
        // SAFETY: the pointers name constants in this module.
        unsafe {
            let _ = profiles.EnableLanguageProfile(&CLSID, LANGID, &PROFILE, true);
        }
    }
    Ok(())
}

/// Removes the profile, the categories, the class and its keys.
pub(super) fn unregister() -> Result<()> {
    if let Ok(_com) = Com::init() {
        if let Ok(manager) = profile_manager() {
            // SAFETY: the pointers name constants in this module.
            unsafe {
                let _ = manager.UnregisterProfile(&CLSID, LANGID, &PROFILE, 0);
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
            // SAFETY: the pointers name constants in this module.
            unsafe {
                let _ = profiles.RemoveLanguageProfile(&CLSID, LANGID, &PROFILE);
                let _ = profiles.Unregister(&CLSID);
            }
        }
    }
    // Both hives are cleaned: an elevated install leaves machine keys behind
    // for an unprivileged removal, and the per-user fallback may hold a class
    // entry of its own.
    for hive in [Hive::machine(), Hive::user()] {
        let _ = delete_tree(hive.root, &hive.tip_path());
        let _ = delete_tree(hive.root, &hive.class_path());
    }
    Ok(())
}
