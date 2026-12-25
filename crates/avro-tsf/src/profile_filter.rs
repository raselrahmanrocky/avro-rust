//! Strict identity filtering and activation for Avro's Windows input profiles.
//!
//! Avro registers three TSF profiles under one class id. Other input methods
//! and legacy keyboard layouts can also register profiles under `bn-BD` or
//! `en-US`, so matching by language alone would mistake them for Avro. The
//! helpers here recognise only the exact `(clsid, guidProfile, langid, type)`
//! tuples Avro registers, plus the genuine native US keyboard layout.

use avro_ipc::WindowsProfileKind;
use windows::Win32::Foundation::{E_FAIL, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{HKL, KLF_NOTELLSHELL, LoadKeyboardLayoutW};
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, ITfInputProcessorProfileMgr,
    TF_INPUTPROCESSORPROFILE, TF_IPPMF_FORPROCESS, TF_IPPMF_FORSESSION,
    TF_PROFILETYPE_INPUTPROCESSOR, TF_PROFILETYPE_KEYBOARDLAYOUT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, PostMessageW, WM_INPUTLANGCHANGEREQUEST,
};
use windows::core::{Error, GUID, IUnknown, Result, w};

use crate::windows::CLSID;
use crate::windows::profiles;

/// The COM class id Avro's text service registers under.
pub const AVRO_TEXT_SERVICE_CLSID: GUID = CLSID;
/// The `bn-BD` phonetic profile GUID.
pub const GUID_PROFILE_PHONETIC: GUID = profiles::PROFILE_PHONETIC;
/// The `bn-BD` fixed-layout profile GUID.
pub const GUID_PROFILE_FIXED: GUID = profiles::PROFILE_FIXED;
/// The `en-US` ANSI output profile GUID.
pub const GUID_PROFILE_ANSI: GUID = profiles::PROFILE_ANSI;
/// Bengali (Bangladesh), the language of the phonetic and fixed profiles.
pub const LANGID_BANGLA: u16 = profiles::LANGID_BANGLA;
/// English (United States), the language of the ANSI profile and native US.
pub const LANGID_ENGLISH: u16 = profiles::LANGID_ENGLISH;
/// The HKL value of the genuine native US keyboard layout (`0x04090409`).
pub const NATIVE_US_HKL: usize = 0x0409_0409;

const ACTIVATION_FLAGS: u32 = TF_IPPMF_FORPROCESS | TF_IPPMF_FORSESSION;

/// One of the three TSF profiles registered by Avro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvroProfileId {
    /// Avro Keyboard - Phonetic under `bn-BD`.
    Phonetic,
    /// Avro Keyboard - Fixed under `bn-BD`.
    Fixed,
    /// Avro Keyboard - ANSI under `en-US`.
    Ansi,
}

impl AvroProfileId {
    /// The IPC-facing profile kind for this Avro profile.
    #[must_use]
    pub fn kind(self) -> WindowsProfileKind {
        match self {
            Self::Phonetic => WindowsProfileKind::AvroPhonetic,
            Self::Fixed => WindowsProfileKind::AvroFixed,
            Self::Ansi => WindowsProfileKind::AvroAnsi,
        }
    }
}

/// Returns the Avro profile a TSF profile record names, if it is one of ours.
///
/// Every component of the identity must match: the input-processor profile
/// type, Avro's class id, the exact profile GUID and the language id that GUID
/// was registered under. Any profile from another class id, including a
/// third-party layout under the same language, returns `None`.
#[must_use]
pub fn identify_tsf_profile(profile: &TF_INPUTPROCESSORPROFILE) -> Option<AvroProfileId> {
    if profile.dwProfileType != TF_PROFILETYPE_INPUTPROCESSOR
        || profile.clsid != AVRO_TEXT_SERVICE_CLSID
    {
        return None;
    }
    if profile.langid == LANGID_BANGLA && profile.guidProfile == GUID_PROFILE_PHONETIC {
        Some(AvroProfileId::Phonetic)
    } else if profile.langid == LANGID_BANGLA && profile.guidProfile == GUID_PROFILE_FIXED {
        Some(AvroProfileId::Fixed)
    } else if profile.langid == LANGID_ENGLISH && profile.guidProfile == GUID_PROFILE_ANSI {
        Some(AvroProfileId::Ansi)
    } else {
        None
    }
}

/// Whether a TSF profile record is the genuine native US keyboard layout.
///
/// The anchored identity is `TF_PROFILETYPE_KEYBOARDLAYOUT`, `langid 0x0409`,
/// a zero class id and `HKL 0x04090409`. Third-party layouts under `en-US`
/// carry custom high-word device ids such as `0xE0200409` and never match.
#[must_use]
pub fn is_native_us_keyboard(profile: &TF_INPUTPROCESSORPROFILE) -> bool {
    profile.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT
        && profile.langid == LANGID_ENGLISH
        && profile.clsid == GUID::zeroed()
        && hkl_value(profile.hkl) == NATIVE_US_HKL
}

/// Whether a TSF profile record is a standard OS keyboard layout.
///
/// A standard layout has its language id in both halves of the HKL (for
/// example `0x04090409` or `0x08090809`), so third-party layouts with custom
/// high-word device ids are excluded.
#[must_use]
pub fn is_standard_os_layout(profile: &TF_INPUTPROCESSORPROFILE) -> bool {
    if profile.dwProfileType != TF_PROFILETYPE_KEYBOARDLAYOUT || profile.clsid != GUID::zeroed() {
        return false;
    }
    let value = hkl_value(profile.hkl);
    let language = value & 0xFFFF;
    language != 0 && language == (value >> 16) & 0xFFFF
}

fn hkl_value(hkl: HKL) -> usize {
    hkl.0 as usize
}

fn same_profile(left: &TF_INPUTPROCESSORPROFILE, right: &TF_INPUTPROCESSORPROFILE) -> bool {
    left.dwProfileType == right.dwProfileType
        && left.langid == right.langid
        && left.clsid == right.clsid
        && left.guidProfile == right.guidProfile
        && hkl_value(left.hkl) == hkl_value(right.hkl)
}

/// Finds the genuine native US keyboard profile, falling back to the first
/// standard OS layout under `en-US` when native US is not installed.
///
/// # Errors
///
/// When `EnumProfiles(0x0409)` fails or contains no standard OS layout.
pub fn find_native_us_keyboard(
    manager: &ITfInputProcessorProfileMgr,
) -> Result<TF_INPUTPROCESSORPROFILE> {
    // SAFETY: the manager is live; enumeration asks for the en-US profile list.
    let profiles = unsafe { manager.EnumProfiles(LANGID_ENGLISH) }?;
    let mut fallback = None;
    loop {
        let mut entries = [TF_INPUTPROCESSORPROFILE::default()];
        let mut fetched = 0_u32;
        // SAFETY: `entries` is writable for its whole length and `fetched` is
        // a live out-pointer.
        let result = unsafe { profiles.Next(&mut entries, &raw mut fetched) };
        if result.is_err() || fetched == 0 {
            break;
        }
        let profile = entries[0];
        if is_native_us_keyboard(&profile) {
            return Ok(profile);
        }
        if fallback.is_none() && is_standard_os_layout(&profile) {
            fallback = Some(profile);
        }
    }
    fallback.ok_or_else(|| Error::from_hresult(E_FAIL))
}

/// Posts the direct language-change request for hosts where the profile
/// manager cannot move the foreground thread to a keyboard layout.
///
/// A TIP such as Avro ANSI reports the same substitute HKL as native US, so
/// comparing layouts alone cannot tell that the TIP is still active. The
/// request is posted whenever the manager did not already report native US.
fn post_native_us_fallback(hkl: HKL) {
    // SAFETY: the foreground window handle is returned by the platform.
    let window = unsafe { GetForegroundWindow() };
    if !window.0.is_null() {
        // SAFETY: the foreground window is live and the remaining parameters
        // are plain message values.
        let _ = unsafe {
            PostMessageW(
                Some(window),
                WM_INPUTLANGCHANGEREQUEST,
                WPARAM(0),
                LPARAM(hkl.0 as isize),
            )
        };
    }
}

/// Whether the profile manager currently has `kind` active.
#[must_use]
pub fn profile_kind_is_active(
    manager: &ITfInputProcessorProfileMgr,
    kind: WindowsProfileKind,
) -> bool {
    let mut profile = TF_INPUTPROCESSORPROFILE::default();
    // SAFETY: the manager is live and the output structure is writable.
    if unsafe { manager.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut profile) }.is_err() {
        return false;
    }
    match kind {
        WindowsProfileKind::SystemEnglish => match find_native_us_keyboard(manager) {
            Ok(target) => same_profile(&profile, &target),
            Err(_) => is_native_us_keyboard(&profile),
        },
        _ => {
            matches!(identify_tsf_profile(&profile), Some(id) if id.kind() == kind)
        }
    }
}

/// Reads the foreground keyboard profile from the manager.
fn active_profile(manager: &ITfInputProcessorProfileMgr) -> Option<TF_INPUTPROCESSORPROFILE> {
    let mut profile = TF_INPUTPROCESSORPROFILE::default();
    // SAFETY: the manager is live and the output structure is writable.
    unsafe { manager.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut profile) }
        .ok()
        .map(|()| profile)
}

/// Removes an Avro text-service profile from the active selection.
///
/// Windows falls back to the keyboard layout for that language, which is the
/// genuine native US layout when the removed profile was Avro ANSI under
/// `en-US`. This is needed because activating the native layout directly does
/// not displace an active TIP that reports the same substitute HKL.
fn deactivate_avro_profile(
    manager: &ITfInputProcessorProfileMgr,
    langid: u16,
    guid: GUID,
) -> Result<()> {
    let clsid = AVRO_TEXT_SERVICE_CLSID;
    // SAFETY: the manager is live and the identifiers are the exact profile
    // this service registered.
    unsafe {
        manager.DeactivateProfile(
            TF_PROFILETYPE_INPUTPROCESSOR,
            langid,
            &raw const clsid,
            &raw const guid,
            HKL::default(),
            ACTIVATION_FLAGS,
        )
    }
}

/// Activates one of Avro's profiles or the native US keyboard on `manager`.
///
/// Avro profiles are activated directly with their exact registered identity,
/// never through loose enumeration. `SystemEnglish` activates the exact native
/// US record returned by [`find_native_us_keyboard`].
///
/// # Errors
///
/// When the target profile cannot be found or Windows refuses activation.
pub(crate) fn activate_on_manager(
    manager: &ITfInputProcessorProfileMgr,
    target: WindowsProfileKind,
) -> Result<()> {
    if profile_kind_is_active(manager, target) {
        return Ok(());
    }
    match target {
        WindowsProfileKind::SystemEnglish => {
            if let Some(active) = active_profile(manager) {
                if is_native_us_keyboard(&active) {
                    return Ok(());
                }
                let displaced = if identify_tsf_profile(&active) == Some(AvroProfileId::Ansi) {
                    deactivate_avro_profile(manager, LANGID_ENGLISH, GUID_PROFILE_ANSI).is_ok()
                } else {
                    let clsid = AVRO_TEXT_SERVICE_CLSID;
                    let ansi_guid = GUID_PROFILE_ANSI;
                    // SAFETY: the manager is live and the identifiers are the
                    // exact ANSI profile this service registered.
                    let activated = unsafe {
                        manager.ActivateProfile(
                            TF_PROFILETYPE_INPUTPROCESSOR,
                            LANGID_ENGLISH,
                            &raw const clsid,
                            &raw const ansi_guid,
                            HKL::default(),
                            ACTIVATION_FLAGS,
                        )
                    };
                    activated.is_ok()
                        && deactivate_avro_profile(manager, LANGID_ENGLISH, GUID_PROFILE_ANSI)
                            .is_ok()
                };
                if displaced {
                    return Ok(());
                }
            }
            let (profile_type, langid, clsid, guidprofile, hkl) =
                match find_native_us_keyboard(manager) {
                    Ok(profile) => (
                        profile.dwProfileType,
                        profile.langid,
                        profile.clsid,
                        profile.guidProfile,
                        profile.hkl,
                    ),
                    Err(_) => {
                        let empty = GUID::zeroed();
                        // SAFETY: the layout name is static and NUL-terminated.
                        let hkl = unsafe { LoadKeyboardLayoutW(w!("00000409"), KLF_NOTELLSHELL) }
                            .unwrap_or_default();
                        (
                            TF_PROFILETYPE_KEYBOARDLAYOUT,
                            LANGID_ENGLISH,
                            empty,
                            empty,
                            hkl,
                        )
                    }
                };
            // SAFETY: the manager is live and the identifiers describe the
            // requested keyboard layout profile.
            let result = unsafe {
                manager.ActivateProfile(
                    profile_type,
                    langid,
                    &raw const clsid,
                    &raw const guidprofile,
                    hkl,
                    ACTIVATION_FLAGS,
                )
            };
            if result.is_ok() {
                post_native_us_fallback(hkl);
            }
            result
        }
        _ => {
            let Some(spec) = profiles::spec_for_kind(target) else {
                return Err(Error::from_hresult(E_FAIL));
            };
            let clsid = AVRO_TEXT_SERVICE_CLSID;
            // SAFETY: the manager is live and the identifiers are the exact
            // profile this service registered.
            unsafe {
                manager.ActivateProfile(
                    TF_PROFILETYPE_INPUTPROCESSOR,
                    spec.langid,
                    &raw const clsid,
                    &raw const spec.guid,
                    HKL::default(),
                    ACTIVATION_FLAGS,
                )
            }
        }
    }
}

struct ComApartment {
    owned: bool,
}

impl ComApartment {
    fn init() -> Result<Self> {
        // SAFETY: no reserved pointer and a fixed apartment model are allowed.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.0 < 0 {
            if hr.0 != 0x8001_0106u32 as i32 {
                return Err(Error::from_hresult(hr));
            }
            return Ok(Self { owned: false });
        }
        Ok(Self { owned: true })
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: balanced with the successful CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
    }
}

fn create_profile_manager() -> Result<ITfInputProcessorProfileMgr> {
    // SAFETY: the class id names the platform profile manager and the requested
    // interface is an in-process COM interface.
    unsafe {
        CoCreateInstance(
            &CLSID_TF_InputProcessorProfiles,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    }
}

/// Activates one of Avro's profiles or the native US keyboard layout.
///
/// # Errors
///
/// When COM cannot be initialised, the profile manager cannot be created, or
/// Windows refuses the activation.
pub fn activate_windows_profile(target: WindowsProfileKind) -> Result<()> {
    let _apartment = ComApartment::init()?;
    let manager = create_profile_manager()?;
    activate_on_manager(&manager, target)
}

/// Alias for [`activate_windows_profile`], matching the IPC profile names.
///
/// # Errors
///
/// When COM cannot be initialised, the profile manager cannot be created, or
/// Windows refuses the activation.
pub fn activate_target_profile(target: WindowsProfileKind) -> Result<()> {
    activate_windows_profile(target)
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;

    use super::*;

    fn hkl(value: usize) -> HKL {
        HKL(value as *mut c_void)
    }

    fn profile(
        profile_type: u32,
        langid: u16,
        clsid: GUID,
        guid_profile: GUID,
        hkl_value: usize,
    ) -> TF_INPUTPROCESSORPROFILE {
        TF_INPUTPROCESSORPROFILE {
            dwProfileType: profile_type,
            langid,
            clsid,
            guidProfile: guid_profile,
            hkl: hkl(hkl_value),
            ..Default::default()
        }
    }

    #[test]
    fn identifies_only_the_three_registered_avro_profiles() {
        let cases = [
            (
                profile(
                    TF_PROFILETYPE_INPUTPROCESSOR,
                    LANGID_BANGLA,
                    AVRO_TEXT_SERVICE_CLSID,
                    GUID_PROFILE_PHONETIC,
                    NATIVE_US_HKL,
                ),
                AvroProfileId::Phonetic,
                WindowsProfileKind::AvroPhonetic,
            ),
            (
                profile(
                    TF_PROFILETYPE_INPUTPROCESSOR,
                    LANGID_BANGLA,
                    AVRO_TEXT_SERVICE_CLSID,
                    GUID_PROFILE_FIXED,
                    NATIVE_US_HKL,
                ),
                AvroProfileId::Fixed,
                WindowsProfileKind::AvroFixed,
            ),
            (
                profile(
                    TF_PROFILETYPE_INPUTPROCESSOR,
                    LANGID_ENGLISH,
                    AVRO_TEXT_SERVICE_CLSID,
                    GUID_PROFILE_ANSI,
                    NATIVE_US_HKL,
                ),
                AvroProfileId::Ansi,
                WindowsProfileKind::AvroAnsi,
            ),
        ];
        for (record, id, kind) in cases {
            assert_eq!(identify_tsf_profile(&record), Some(id));
            assert_eq!(id.kind(), kind);
        }
    }

    #[test]
    fn rejects_foreign_classes_unknown_guids_and_wrong_identity_fields() {
        let foreign_clsid = GUID::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888);
        let unknown_guid = GUID::from_u128(0x9999_aaaa_bbbb_cccc_dddd_eeee_ffff_0001);
        let records = [
            profile(
                TF_PROFILETYPE_INPUTPROCESSOR,
                LANGID_BANGLA,
                foreign_clsid,
                GUID_PROFILE_PHONETIC,
                0,
            ),
            profile(
                TF_PROFILETYPE_INPUTPROCESSOR,
                LANGID_BANGLA,
                AVRO_TEXT_SERVICE_CLSID,
                unknown_guid,
                0,
            ),
            profile(
                TF_PROFILETYPE_KEYBOARDLAYOUT,
                LANGID_BANGLA,
                AVRO_TEXT_SERVICE_CLSID,
                GUID_PROFILE_PHONETIC,
                0,
            ),
            profile(
                TF_PROFILETYPE_INPUTPROCESSOR,
                LANGID_ENGLISH,
                AVRO_TEXT_SERVICE_CLSID,
                GUID_PROFILE_PHONETIC,
                0,
            ),
            profile(
                TF_PROFILETYPE_INPUTPROCESSOR,
                LANGID_BANGLA,
                AVRO_TEXT_SERVICE_CLSID,
                GUID_PROFILE_ANSI,
                0,
            ),
        ];
        for record in records {
            assert_eq!(identify_tsf_profile(&record), None);
        }
    }

    #[test]
    fn recognises_only_the_genuine_native_us_keyboard() {
        let native = profile(
            TF_PROFILETYPE_KEYBOARDLAYOUT,
            LANGID_ENGLISH,
            GUID::zeroed(),
            GUID::zeroed(),
            NATIVE_US_HKL,
        );
        assert!(is_native_us_keyboard(&native));
        assert!(is_standard_os_layout(&native));

        let uk = profile(
            TF_PROFILETYPE_KEYBOARDLAYOUT,
            LANGID_ENGLISH,
            GUID::zeroed(),
            GUID::zeroed(),
            0x0809_0809,
        );
        assert!(!is_native_us_keyboard(&uk));
        assert!(is_standard_os_layout(&uk));

        let third_party_records = [
            // Lipighor-style en-US layouts with custom high-word device ids.
            profile(
                TF_PROFILETYPE_KEYBOARDLAYOUT,
                LANGID_ENGLISH,
                GUID::zeroed(),
                GUID::zeroed(),
                0xE020_0409,
            ),
            profile(
                TF_PROFILETYPE_KEYBOARDLAYOUT,
                LANGID_ENGLISH,
                GUID::zeroed(),
                GUID::zeroed(),
                0x0001_0409,
            ),
            // A third-party TIP that happens to use its own class id.
            profile(
                TF_PROFILETYPE_INPUTPROCESSOR,
                LANGID_ENGLISH,
                GUID::from_u128(0xaaaa_bbbb_cccc_dddd_eeee_ffff_0000_0001),
                GUID::from_u128(0xaaaa_bbbb_cccc_dddd_eeee_ffff_0000_0002),
                0xE020_0409,
            ),
        ];
        for record in third_party_records {
            assert_eq!(identify_tsf_profile(&record), None);
            assert!(!is_native_us_keyboard(&record));
            assert!(!is_standard_os_layout(&record));
        }
    }

    #[test]
    fn native_us_requires_zero_clsid_type_and_langid() {
        let wrong_clsid = profile(
            TF_PROFILETYPE_KEYBOARDLAYOUT,
            LANGID_ENGLISH,
            GUID_PROFILE_ANSI,
            GUID::zeroed(),
            NATIVE_US_HKL,
        );
        let wrong_type = profile(
            TF_PROFILETYPE_INPUTPROCESSOR,
            LANGID_ENGLISH,
            GUID::zeroed(),
            GUID::zeroed(),
            NATIVE_US_HKL,
        );
        let wrong_langid = profile(
            TF_PROFILETYPE_KEYBOARDLAYOUT,
            LANGID_BANGLA,
            GUID::zeroed(),
            GUID::zeroed(),
            NATIVE_US_HKL,
        );
        for record in [wrong_clsid, wrong_type, wrong_langid] {
            assert!(!is_native_us_keyboard(&record));
        }
    }
}
