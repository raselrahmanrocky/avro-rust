//! Lifecycle for Avro's three Windows TSF language profiles.
//!
//! Windows only allows an elevated process to define TSF profiles, so the
//! installer registers Avro's three profiles disabled:
//!
//! * `Avro Keyboard - Phonetic` (`bn-BD`)
//! * `Avro Keyboard - Fixed` (`bn-BD`)
//! * `Avro Keyboard - ANSI` (`en-US`)
//!
//! While `Avro Keyboard.exe` runs, this module enables only the selected
//! profiles and pairs `ITfInputProcessorProfiles::EnableLanguageProfile` with
//! `input.dll!InstallLayoutOrTip` so they appear in the Language Bar and
//! Win+Space. Disabling reverses both per user, and on exit every managed
//! profile is switched away from, disabled and removed from the language list
//! so none is visible while Avro is closed. Missing definitions can still be
//! created through `ITfInputProcessorProfileMgr::RegisterProfile` when the
//! process is elevated. The profile is registered disabled and then enabled
//! per user, because the Keyman layout notes warn that `bEnabledByDefault`
//! shows a profile in the language switch without installing it in Language
//! Preferences. Every operation filters by the exact
//! `(clsid, guidProfile, langid, profile type)` tuple, so third-party profiles
//! such as BornoTSF, Lipighor and Keyman are never touched.

use avro_config::EnabledProfilesConfig;
use avro_ipc::WindowsProfileKind;

use crate::input_dll;

/// Avro's text-service class id in registry brace form.
pub const AVRO_CLSID: &str = "{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}";
/// The phonetic profile GUID in registry brace form.
pub const GUID_PHONETIC: &str = "{A3E1D6B2-8C4F-4F0A-B7D2-1E9C6A5F3B21}";
/// The fixed-layout profile GUID in registry brace form.
pub const GUID_FIXED: &str = "{B4F2E7C3-9D50-4A1B-8C6E-2F0D7B6A4C32}";
/// The ANSI profile GUID in registry brace form.
pub const GUID_ANSI: &str = "{C5A3F8D4-AE61-4B2C-9D7F-3A1E8C7B5D43}";
/// Bengali (Bangladesh), the language of phonetic and fixed.
pub const LANGID_BANGLA: u16 = 0x0845;
/// English (United States), the language of ANSI and native US.
pub const LANGID_ENGLISH: u16 = 0x0409;
/// The genuine native US keyboard layout handle (`0x04090409`).
pub const NATIVE_US_HKL: usize = 0x0409_0409;
/// The zero GUID in registry brace form.
pub const ZERO_GUID: &str = "{00000000-0000-0000-0000-000000000000}";

/// The TSF profile type of a text-service input processor.
pub const PROFILE_TYPE_INPUT_PROCESSOR: u32 = 1;
/// The TSF profile type of a keyboard layout.
pub const PROFILE_TYPE_KEYBOARD_LAYOUT: u32 = 2;

/// One of the three language-bar profiles Avro manages dynamically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AvroProfile {
    /// Avro Keyboard - Phonetic under `bn-BD`.
    Phonetic,
    /// Avro Keyboard - Fixed under `bn-BD`.
    Fixed,
    /// Avro Keyboard - ANSI under `en-US`.
    Ansi,
}

impl AvroProfile {
    /// All managed profiles in their stable UI order.
    pub const ALL: [Self; 3] = [Self::Phonetic, Self::Fixed, Self::Ansi];

    /// The position of this profile in [`AvroProfile::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Phonetic => 0,
            Self::Fixed => 1,
            Self::Ansi => 2,
        }
    }

    /// The language id this profile is registered under.
    #[must_use]
    pub const fn langid(self) -> u16 {
        match self {
            Self::Phonetic | Self::Fixed => LANGID_BANGLA,
            Self::Ansi => LANGID_ENGLISH,
        }
    }

    /// The profile GUID in registry brace form.
    #[must_use]
    pub const fn guid_string(self) -> &'static str {
        match self {
            Self::Phonetic => GUID_PHONETIC,
            Self::Fixed => GUID_FIXED,
            Self::Ansi => GUID_ANSI,
        }
    }

    /// The description shown in the Windows language flyout.
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Phonetic => "Avro Keyboard - Phonetic",
            Self::Fixed => "Avro Keyboard - Fixed",
            Self::Ansi => "Avro Keyboard - ANSI",
        }
    }

    /// The IPC-facing profile kind for this profile.
    #[must_use]
    pub const fn kind(self) -> WindowsProfileKind {
        match self {
            Self::Phonetic => WindowsProfileKind::AvroPhonetic,
            Self::Fixed => WindowsProfileKind::AvroFixed,
            Self::Ansi => WindowsProfileKind::AvroAnsi,
        }
    }

    /// The managed profile a Windows profile kind names, if any.
    #[must_use]
    pub const fn from_kind(kind: WindowsProfileKind) -> Option<Self> {
        match kind {
            WindowsProfileKind::AvroPhonetic => Some(Self::Phonetic),
            WindowsProfileKind::AvroFixed => Some(Self::Fixed),
            WindowsProfileKind::AvroAnsi => Some(Self::Ansi),
            WindowsProfileKind::SystemEnglish => None,
        }
    }

    /// The `InstallLayoutOrTip` tip id for this profile.
    #[must_use]
    pub fn tip_id(self) -> String {
        input_dll::format_tip_id(self.langid(), AVRO_CLSID, self.guid_string())
    }

    /// Whether the user's configuration wants this profile enabled.
    #[must_use]
    pub const fn enabled_in(self, config: &EnabledProfilesConfig) -> bool {
        match self {
            Self::Phonetic => config.phonetic,
            Self::Fixed => config.fixed,
            Self::Ansi => config.ansi,
        }
    }
}

/// Whether the configuration enables the language-bar profile for `kind`.
///
/// The genuine native US keyboard has no managed profile entry and is always
/// available as the English fallback.
#[must_use]
pub const fn kind_is_enabled(kind: WindowsProfileKind, config: &EnabledProfilesConfig) -> bool {
    match AvroProfile::from_kind(kind) {
        Some(profile) => profile.enabled_in(config),
        None => true,
    }
}

/// Identifies one of Avro's exact profiles by its identity fields.
///
/// Every component must match: the profile type, Avro's class id, the profile
/// GUID and the language id that GUID was registered under. Other vendors'
/// profiles under the same languages return `None`.
#[must_use]
pub fn identify_avro_profile(
    profile_type: u32,
    langid: u16,
    clsid: &str,
    guid: &str,
) -> Option<AvroProfile> {
    if profile_type != PROFILE_TYPE_INPUT_PROCESSOR || !clsid.eq_ignore_ascii_case(AVRO_CLSID) {
        return None;
    }
    AvroProfile::ALL.into_iter().find(|profile| {
        profile.langid() == langid && profile.guid_string().eq_ignore_ascii_case(guid)
    })
}

/// Whether a profile identity is the genuine native US keyboard layout.
///
/// A TIP such as Avro ANSI shares the native US substitute handle, so the
/// profile type, `en-US` language id and zero CLSID/GUID must match as well as
/// `HKL 0x04090409`.
#[must_use]
pub fn is_native_us_profile(
    profile_type: u32,
    langid: u16,
    clsid: &str,
    guid: &str,
    hkl: usize,
) -> bool {
    profile_type == PROFILE_TYPE_KEYBOARD_LAYOUT
        && langid == LANGID_ENGLISH
        && clsid.eq_ignore_ascii_case(ZERO_GUID)
        && guid.eq_ignore_ascii_case(ZERO_GUID)
        && hkl == NATIVE_US_HKL
}

/// Whether a managed profile is registered and enabled in TSF.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProfileState {
    /// The profile exists in TSF's profile enumeration.
    pub registered: bool,
    /// The profile is enabled for the current user.
    pub enabled: bool,
}

/// What reconciliation needs to do for one managed profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileAction {
    /// The profile already matches the configuration.
    None,
    /// Register, enable and add the profile to the language list.
    Enable,
    /// Switch away if active, remove from the language list and unregister.
    Disable,
}

/// Plans the action for one profile from its desired and current state.
#[must_use]
pub const fn profile_action(desired: bool, state: ProfileState) -> ProfileAction {
    if desired {
        if state.registered && state.enabled {
            ProfileAction::None
        } else {
            ProfileAction::Enable
        }
    } else if state.registered || state.enabled {
        ProfileAction::Disable
    } else {
        ProfileAction::None
    }
}

/// Plans the action for each managed profile in [`AvroProfile::ALL`] order.
#[must_use]
pub fn plan_profiles(
    config: &EnabledProfilesConfig,
    states: [ProfileState; 3],
) -> [ProfileAction; 3] {
    [
        profile_action(config.phonetic, states[0]),
        profile_action(config.fixed, states[1]),
        profile_action(config.ansi, states[2]),
    ]
}

/// Whether the Avro text-service class is registered in either COM hive.
#[must_use]
pub fn text_service_installed() -> bool {
    imp::text_service_installed()
}

/// Registers, enables and language-bar-lists one Avro profile.
///
/// The ANSI profile's language-bar tip is managed separately by
/// [`set_ansi_tip_visible`], so enabling it never adds a second `en-US` entry
/// while the native US keyboard is selected.
#[must_use]
pub fn enable_avro_profile(profile: AvroProfile) -> bool {
    imp::enable_avro_profile(profile)
}

/// Shows or hides the language-list tip for `Avro Keyboard - ANSI`.
///
/// The profile definition stays registered, but removing its language-list tip
/// also clears its TSF enabled flag, so while default English is active neither
/// the disabled profile nor its tip adds a second `en-US` input method and
/// Windows shows the single-line `ENG` taskbar indicator instead of stacked
/// `ENG / US`. Selecting ANSI enables the profile again before activation.
#[must_use]
pub fn set_ansi_tip_visible(visible: bool) -> bool {
    imp::set_ansi_tip_visible(visible)
}

/// Whether the ANSI language-list tip should be visible for the given state.
#[must_use]
pub const fn ansi_tip_visible(config_enabled: bool, active_is_ansi: bool) -> bool {
    config_enabled && active_is_ansi
}

/// Switches away if necessary, then disables one profile per user and removes
/// its language-list tip.
#[must_use]
pub fn disable_avro_profile(profile: AvroProfile) -> bool {
    imp::disable_avro_profile(profile)
}

/// Switches the session to the genuine native US keyboard layout.
#[must_use]
pub fn switch_to_native_us_keyboard() -> bool {
    imp::switch_to_native_us_keyboard()
}

/// Switches to native US and removes all three Avro profiles from active use
/// and the language list.
///
/// Installer-provisioned profile definitions remain but are disabled, which is
/// what keeps a later unprivileged launch able to re-enable them.
#[must_use]
pub fn unregister_all_avro_profiles() -> bool {
    imp::unregister_all_avro_profiles()
}

/// Reconciles the active language-bar profiles with the user's selection.
///
/// It enables missing selected profiles, disables unselected profiles
/// (switching away first when the active profile is being disabled) and cleans
/// leftover language-list tips from an earlier crash. Third-party profiles are
/// ignored.
#[must_use]
pub fn reconcile_profiles(config: &EnabledProfilesConfig) -> bool {
    imp::reconcile_profiles(config)
}

/// Alias for [`reconcile_profiles`].
#[must_use]
pub fn sync_registered_profiles(config: &EnabledProfilesConfig) -> bool {
    reconcile_profiles(config)
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicI8, Ordering};

    use avro_config::EnabledProfilesConfig;
    use avro_ipc::WindowsProfileKind;
    use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, WPARAM};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{HKL, KLF_NOTELLSHELL, LoadKeyboardLayoutW};
    use windows::Win32::UI::TextServices::{
        CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, ITfInputProcessorProfileMgr,
        ITfInputProcessorProfiles, TF_INPUTPROCESSORPROFILE, TF_IPP_FLAG_ENABLED,
        TF_IPPMF_FORPROCESS, TF_IPPMF_FORSESSION, TF_PROFILETYPE_INPUTPROCESSOR,
        TF_PROFILETYPE_KEYBOARDLAYOUT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    use windows::core::{GUID, IUnknown, PCWSTR, w};

    use super::{
        AvroProfile, LANGID_BANGLA, LANGID_ENGLISH, NATIVE_US_HKL, ProfileAction, ProfileState,
        plan_profiles,
    };
    use crate::input_dll;

    const AVRO_CLSID: GUID = GUID::from_u128(0x7c0a_4b9e_2d61_4f8a_9b3e_5a1d_8c7f_2e40);
    const PHONETIC_GUID: GUID = GUID::from_u128(0xa3e1_d6b2_8c4f_4f0a_b7d2_1e9c_6a5f_3b21);
    const FIXED_GUID: GUID = GUID::from_u128(0xb4f2_e7c3_9d50_4a1b_8c6e_2f0d_7b6a_4c32);
    const ANSI_GUID: GUID = GUID::from_u128(0xc5a3_f8d4_ae61_4b2c_9d7f_3a1e_8c7b_5d43);
    const ACTIVATION_FLAGS: u32 = TF_IPPMF_FORPROCESS | TF_IPPMF_FORSESSION;

    /// Last known language-list state of each managed profile's tip:
    /// `-1` unknown, `0` absent, `1` installed.
    ///
    /// `InstallLayoutOrTip` rewrites the whole user language list, so the Top
    /// Bar's state broadcasts and every profile switch must not call it again
    /// while this process already knows the entry is right. A fresh process
    /// starts unknown, so the first reconcile still repairs what a crash left
    /// behind.
    static TIP_STATE: [AtomicI8; 3] = [const { AtomicI8::new(-1) }; 3];

    /// Profiles whose `RegisterProfile` call succeeded in this process.
    ///
    /// `RegisterProfile` writes `HKLM` and is idempotent; repeating it on every
    /// switch only retries an elevated write that an unprivileged process
    /// cannot make.
    static PROFILE_REGISTERED: [AtomicBool; 3] = [const { AtomicBool::new(false) }; 3];

    const MACHINE_CLASS_KEY: PCWSTR =
        w!("SOFTWARE\\Classes\\CLSID\\{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}\\InprocServer32");
    const USER_CLASS_KEY: PCWSTR =
        w!("Software\\Classes\\CLSID\\{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}\\InprocServer32");

    struct Com {
        owned: bool,
    }

    impl Com {
        fn init() -> Option<Self> {
            // SAFETY: no reserved pointer and a fixed apartment model are both
            // allowed by the contract.
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            if hr.0 < 0 {
                // RPC_E_CHANGED_MODE means the host already initialized this
                // thread with another apartment; the profile API still works.
                if hr.0 != 0x8001_0106u32 as i32 {
                    return None;
                }
                return Some(Self { owned: false });
            }
            Some(Self { owned: true })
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

    fn guid_for(profile: AvroProfile) -> GUID {
        match profile {
            AvroProfile::Phonetic => PHONETIC_GUID,
            AvroProfile::Fixed => FIXED_GUID,
            AvroProfile::Ansi => ANSI_GUID,
        }
    }

    fn hkl_value(hkl: HKL) -> usize {
        hkl.0 as usize
    }

    fn profile_manager() -> Option<ITfInputProcessorProfileMgr> {
        // SAFETY: the class id names the platform profile manager and the
        // interface is an in-process COM interface.
        unsafe {
            CoCreateInstance(
                &CLSID_TF_InputProcessorProfiles,
                None::<&IUnknown>,
                CLSCTX_INPROC_SERVER,
            )
        }
        .ok()
    }

    fn profile_api() -> Option<ITfInputProcessorProfiles> {
        // SAFETY: as above; this is the same object under another interface.
        unsafe {
            CoCreateInstance(
                &CLSID_TF_InputProcessorProfiles,
                None::<&IUnknown>,
                CLSCTX_INPROC_SERVER,
            )
        }
        .ok()
    }

    fn identify_tsf_profile(profile: &TF_INPUTPROCESSORPROFILE) -> Option<AvroProfile> {
        if profile.dwProfileType != TF_PROFILETYPE_INPUTPROCESSOR || profile.clsid != AVRO_CLSID {
            return None;
        }
        AvroProfile::ALL.into_iter().find(|candidate| {
            profile.langid == candidate.langid() && profile.guidProfile == guid_for(*candidate)
        })
    }

    fn is_native_us(profile: &TF_INPUTPROCESSORPROFILE) -> bool {
        profile.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT
            && profile.langid == LANGID_ENGLISH
            && profile.clsid == GUID::zeroed()
            && profile.guidProfile == GUID::zeroed()
            && hkl_value(profile.hkl) == NATIVE_US_HKL
    }

    fn enumerate_profiles(
        manager: &ITfInputProcessorProfileMgr,
        langid: u16,
    ) -> Vec<TF_INPUTPROCESSORPROFILE> {
        let Ok(profiles) = (unsafe { manager.EnumProfiles(langid) }) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        loop {
            let mut entries = [TF_INPUTPROCESSORPROFILE::default()];
            let mut fetched = 0_u32;
            // SAFETY: `entries` is writable for its whole length and `fetched`
            // is a live out-pointer.
            let result = unsafe { profiles.Next(&mut entries, &raw mut fetched) };
            if result.is_err() || fetched == 0 {
                break;
            }
            out.push(entries[0]);
        }
        out
    }

    fn active_profile(manager: &ITfInputProcessorProfileMgr) -> Option<TF_INPUTPROCESSORPROFILE> {
        let mut profile = TF_INPUTPROCESSORPROFILE::default();
        // SAFETY: the manager is live and the output structure is writable.
        unsafe { manager.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut profile) }
            .ok()
            .map(|()| profile)
    }

    fn active_avro_profile(manager: &ITfInputProcessorProfileMgr) -> Option<AvroProfile> {
        active_profile(manager).and_then(|profile| identify_tsf_profile(&profile))
    }

    fn find_native_us(manager: &ITfInputProcessorProfileMgr) -> Option<TF_INPUTPROCESSORPROFILE> {
        enumerate_profiles(manager, LANGID_ENGLISH)
            .into_iter()
            .find(is_native_us)
    }

    fn profile_state(manager: &ITfInputProcessorProfileMgr, profile: AvroProfile) -> ProfileState {
        enumerate_profiles(manager, profile.langid())
            .into_iter()
            .find(|entry| identify_tsf_profile(entry) == Some(profile))
            .map_or(ProfileState::default(), |entry| ProfileState {
                registered: true,
                enabled: entry.dwFlags & TF_IPP_FLAG_ENABLED != 0,
            })
    }

    /// Enumerates both Avro languages once and fills all three states.
    ///
    /// Repeated `EnumProfiles` calls per profile add up in the startup and
    /// settings paths; one pass per language is enough.
    fn profile_states(manager: &ITfInputProcessorProfileMgr) -> [ProfileState; 3] {
        let mut states = [ProfileState::default(); 3];
        for langid in [LANGID_BANGLA, LANGID_ENGLISH] {
            for entry in enumerate_profiles(manager, langid) {
                if let Some(profile) = identify_tsf_profile(&entry) {
                    states[profile.index()] = ProfileState {
                        registered: true,
                        enabled: entry.dwFlags & TF_IPP_FLAG_ENABLED != 0,
                    };
                }
            }
        }
        states
    }

    fn tip_state(profile: AvroProfile) -> i8 {
        TIP_STATE[profile.index()].load(Ordering::Relaxed)
    }

    fn set_tip_state(profile: AvroProfile, state: i8) {
        TIP_STATE[profile.index()].store(state, Ordering::Relaxed);
    }

    /// Installs or removes one profile's language-list tip, skipping the call
    /// when this process already knows the entry is in that state.
    ///
    /// Returns `(ok, changed)`. `changed` is true only when an OS call ran.
    fn set_tip(profile: AvroProfile, present: bool) -> (bool, bool) {
        let want = i8::from(present);
        if tip_state(profile) == want {
            return (true, false);
        }
        let tip = profile.tip_id();
        let ok = if present {
            input_dll::install_layout_or_tip(&tip)
        } else {
            input_dll::uninstall_layout_or_tip(&tip)
        };
        if ok {
            set_tip_state(profile, want);
        }
        (ok, ok)
    }

    fn key_exists(root: HKEY, path: PCWSTR) -> bool {
        let mut key = HKEY::default();
        // SAFETY: `path` is a constant NUL-terminated key name and `key` is a
        // live out-pointer.
        let status = unsafe { RegOpenKeyExW(root, path, None, KEY_READ, &raw mut key) };
        if status != ERROR_SUCCESS {
            return false;
        }
        // SAFETY: the key was opened above and is closed exactly once.
        unsafe {
            let _ = RegCloseKey(key);
        }
        true
    }

    pub(super) fn text_service_installed() -> bool {
        key_exists(HKEY_LOCAL_MACHINE, MACHINE_CLASS_KEY)
            || key_exists(HKEY_CURRENT_USER, USER_CLASS_KEY)
    }

    fn broadcast_setting_change() {
        let mut value: Vec<u16> = "2".encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `value` is NUL-terminated for the duration of the call; a
        // broadcast with a timeout never blocks on a hung window.
        let _ = unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(value.as_mut_ptr() as isize),
                SMTO_ABORTIFHUNG,
                500,
                None,
            )
        };
    }

    fn native_us_hkl(manager: &ITfInputProcessorProfileMgr) -> HKL {
        if let Some(profile) = find_native_us(manager) {
            return profile.hkl;
        }
        // SAFETY: the layout id is a constant system layout; loading it without
        // activation ensures the HKL exists for the activation below.
        let _ = unsafe { LoadKeyboardLayoutW(w!("00000409"), KLF_NOTELLSHELL) };
        HKL(NATIVE_US_HKL as *mut c_void)
    }

    pub(super) fn switch_to_native_us_keyboard() -> bool {
        let _com = Com::init();
        // Let locale_sync move the foreground host (and post the language
        // change request where the profile manager cannot reach another
        // process) before applying the session-wide fallback.
        let mut changed =
            crate::locale_sync::switch_windows_profile(WindowsProfileKind::SystemEnglish, 1);
        let Some(manager) = profile_manager() else {
            broadcast_setting_change();
            return changed;
        };
        if active_profile(&manager).is_some_and(|profile| is_native_us(&profile)) {
            broadcast_setting_change();
            return changed;
        }
        if let Some(active) = active_avro_profile(&manager) {
            let clsid = AVRO_CLSID;
            let guid = guid_for(active);
            // SAFETY: the identifiers are the exact active Avro profile read
            // from the profile manager.
            let _ = unsafe {
                manager.DeactivateProfile(
                    TF_PROFILETYPE_INPUTPROCESSOR,
                    active.langid(),
                    &raw const clsid,
                    &raw const guid,
                    HKL::default(),
                    ACTIVATION_FLAGS,
                )
            };
        }
        let zero = GUID::zeroed();
        let hkl = native_us_hkl(&manager);
        let targets = find_native_us(&manager);
        let activated = if let Some(target) = targets {
            // SAFETY: every field comes from the exact native US profile
            // record returned by the manager.
            unsafe {
                manager.ActivateProfile(
                    target.dwProfileType,
                    target.langid,
                    &raw const target.clsid,
                    &raw const target.guidProfile,
                    target.hkl,
                    ACTIVATION_FLAGS,
                )
            }
            .is_ok()
        } else {
            // SAFETY: the zero ids, en-US language id and exact `0x04090409`
            // handle name the genuine native US keyboard layout.
            unsafe {
                manager.ActivateProfile(
                    TF_PROFILETYPE_KEYBOARDLAYOUT,
                    LANGID_ENGLISH,
                    &raw const zero,
                    &raw const zero,
                    hkl,
                    ACTIVATION_FLAGS,
                )
            }
            .is_ok()
        };
        changed |= activated;
        broadcast_setting_change();
        changed
    }

    /// Registers one profile when it is missing, enables it and installs its
    /// language-list tip. Returns `(ok, changed)`; the caller broadcasts once.
    fn enable_profile(
        manager: &ITfInputProcessorProfileMgr,
        api: Option<&ITfInputProcessorProfiles>,
        profile: AvroProfile,
        state: ProfileState,
    ) -> (bool, bool) {
        let guid = guid_for(profile);
        let index = profile.index();
        let mut changed = false;
        let mut registered = state.registered || PROFILE_REGISTERED[index].load(Ordering::Relaxed);
        if !registered {
            if let Some(api) = api {
                // SAFETY: `api` is the live profile manager and the class id
                // names this module's registered COM server.
                let _ = unsafe { api.Register(&AVRO_CLSID) };
            }
            let description: Vec<u16> = profile.description().encode_utf16().collect();
            let icon: Vec<u16> = Vec::new();
            // SAFETY: the system US layout only adds a reference to an existing
            // layout; the fallback handle is the genuine native US HKL.
            let substitute = unsafe { LoadKeyboardLayoutW(w!("00000409"), KLF_NOTELLSHELL) }
                .unwrap_or(HKL(NATIVE_US_HKL as *mut c_void));
            // Register disabled and enable per user below: `bEnabledByDefault`
            // would show the profile in the language switch without installing
            // it in Language Preferences.
            // SAFETY: the class/profile ids and strings are live for the call.
            if unsafe {
                manager.RegisterProfile(
                    &AVRO_CLSID,
                    profile.langid(),
                    &guid,
                    &description,
                    &icon,
                    u32::MAX,
                    substitute,
                    0,
                    false,
                    0,
                )
            }
            .is_ok()
            {
                registered = true;
                PROFILE_REGISTERED[index].store(true, Ordering::Relaxed);
                changed = true;
            }
        }
        if !state.enabled
            && let Some(api) = api
        {
            // SAFETY: the profile identifiers are the exact registered tuple.
            let _ =
                unsafe { api.EnableLanguageProfile(&AVRO_CLSID, profile.langid(), &guid, true) };
            changed = true;
        }
        let tip_installed = if profile == AvroProfile::Ansi {
            // ANSI's tip follows activation; see `set_ansi_tip_visible`.
            true
        } else {
            let (ok, touched) = set_tip(profile, true);
            changed |= touched;
            ok
        };
        let now = profile_state(manager, profile);
        (
            (registered || now.registered) && now.enabled && tip_installed,
            changed,
        )
    }

    pub(super) fn enable_avro_profile(profile: AvroProfile) -> bool {
        if !text_service_installed() {
            return false;
        }
        let Some(_com) = Com::init() else {
            return false;
        };
        let Some(manager) = profile_manager() else {
            return false;
        };
        let state = profile_state(&manager, profile);
        if profile == AvroProfile::Ansi && state.registered && state.enabled {
            // Already active for this user. The ANSI switch path calls this on
            // every selection, so no registry write or broadcast is needed.
            return true;
        }
        let (ok, changed) = enable_profile(&manager, profile_api().as_ref(), profile, state);
        if changed {
            broadcast_setting_change();
        }
        ok
    }

    pub(super) fn set_ansi_tip_visible(visible: bool) -> bool {
        let (ok, changed) = set_tip(AvroProfile::Ansi, visible);
        if changed {
            broadcast_setting_change();
        }
        ok
    }

    /// Disables one profile per user and removes its language-list tip.
    /// Returns `(ok, changed)`; the caller broadcasts once.
    fn deactivate_profile(
        manager: &ITfInputProcessorProfileMgr,
        api: Option<&ITfInputProcessorProfiles>,
        profile: AvroProfile,
    ) -> (bool, bool) {
        let mut changed = false;
        if profile_state(manager, profile).enabled {
            let guid = guid_for(profile);
            if let Some(api) = api {
                // SAFETY: the ids are the exact profile tuple.
                let _ = unsafe {
                    api.EnableLanguageProfile(&AVRO_CLSID, profile.langid(), &guid, false)
                };
                changed = true;
            }
        }
        let (_, touched) = set_tip(profile, false);
        changed |= touched;
        (!profile_state(manager, profile).enabled, changed)
    }

    pub(super) fn disable_avro_profile(profile: AvroProfile) -> bool {
        let Some(_com) = Com::init() else {
            return false;
        };
        let Some(manager) = profile_manager() else {
            return false;
        };
        if active_avro_profile(&manager) == Some(profile) {
            let _ = switch_to_native_us_keyboard();
        }
        let (disabled, changed) = deactivate_profile(&manager, profile_api().as_ref(), profile);
        if changed {
            broadcast_setting_change();
        }
        disabled
    }

    pub(super) fn unregister_all_avro_profiles() -> bool {
        let Some(_com) = Com::init() else {
            return false;
        };
        let Some(manager) = profile_manager() else {
            return false;
        };
        if active_avro_profile(&manager).is_some() {
            let _ = switch_to_native_us_keyboard();
        }
        let api = profile_api();
        let states = profile_states(&manager);
        let mut disabled = true;
        let mut changed = false;
        for (profile, state) in AvroProfile::ALL.into_iter().zip(states) {
            // A profile that is already disabled and whose tip this process
            // knows is absent needs no call. An unknown tip still gets one
            // removal so leftovers from a crash are cleaned.
            if !state.enabled && tip_state(profile) == 0 {
                continue;
            }
            let (ok, touched) = deactivate_profile(&manager, api.as_ref(), profile);
            disabled &= ok;
            changed |= touched;
        }
        if changed {
            broadcast_setting_change();
        }
        disabled
    }

    pub(super) fn reconcile_profiles(config: &EnabledProfilesConfig) -> bool {
        if !text_service_installed() {
            return unregister_all_avro_profiles();
        }
        let Some(_com) = Com::init() else {
            return false;
        };
        let Some(manager) = profile_manager() else {
            return false;
        };
        if let Some(active) = active_avro_profile(&manager) {
            if !active.enabled_in(config) {
                let _ = switch_to_native_us_keyboard();
            }
        }
        let states = profile_states(&manager);
        let actions = plan_profiles(config, states);
        let api = profile_api();
        let mut ok = true;
        let mut changed = false;
        for ((profile, action), state) in AvroProfile::ALL.into_iter().zip(actions).zip(states) {
            match action {
                ProfileAction::Enable => {
                    let (enabled, touched) = enable_profile(&manager, api.as_ref(), profile, state);
                    ok &= enabled;
                    changed |= touched;
                }
                ProfileAction::Disable => {
                    let (disabled, touched) = deactivate_profile(&manager, api.as_ref(), profile);
                    ok &= disabled;
                    changed |= touched;
                }
                ProfileAction::None => {
                    if profile.enabled_in(config) {
                        // The registry already matches. The first reconcile of
                        // a process repairs a crash between RegisterProfile and
                        // InstallLayoutOrTip; later ones skip the full user
                        // language-list rewrite. ANSI's tip follows activation
                        // and is reconciled below.
                        if profile != AvroProfile::Ansi {
                            let (installed, touched) = set_tip(profile, true);
                            ok &= installed;
                            changed |= touched;
                        }
                    } else {
                        // Clean a language-list entry left behind without a
                        // registered profile.
                        let (_, touched) = set_tip(profile, false);
                        changed |= touched;
                    }
                }
            }
        }
        let active_is_ansi = active_avro_profile(&manager) == Some(AvroProfile::Ansi);
        let want_ansi_tip = super::ansi_tip_visible(config.ansi, active_is_ansi);
        let (installed, touched) = set_tip(AvroProfile::Ansi, want_ansi_tip);
        ok &= installed;
        changed |= touched;
        if changed {
            broadcast_setting_change();
        }
        ok
    }
}

#[cfg(not(windows))]
mod imp {
    use avro_config::EnabledProfilesConfig;

    use super::AvroProfile;

    pub(super) fn text_service_installed() -> bool {
        false
    }

    pub(super) fn enable_avro_profile(_profile: AvroProfile) -> bool {
        false
    }

    pub(super) fn set_ansi_tip_visible(_visible: bool) -> bool {
        true
    }

    pub(super) fn disable_avro_profile(_profile: AvroProfile) -> bool {
        false
    }

    pub(super) fn switch_to_native_us_keyboard() -> bool {
        false
    }

    pub(super) fn unregister_all_avro_profiles() -> bool {
        true
    }

    pub(super) fn reconcile_profiles(_config: &EnabledProfilesConfig) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_table_matches_the_windows_contract() {
        assert_eq!(AvroProfile::ALL.len(), 3);
        assert_eq!(AvroProfile::Phonetic.langid(), 0x0845);
        assert_eq!(AvroProfile::Fixed.langid(), 0x0845);
        assert_eq!(AvroProfile::Ansi.langid(), 0x0409);
        assert_eq!(
            AvroProfile::Phonetic.tip_id(),
            "0845:{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}{A3E1D6B2-8C4F-4F0A-B7D2-1E9C6A5F3B21}"
        );
        assert_eq!(
            AvroProfile::Fixed.tip_id(),
            "0845:{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}{B4F2E7C3-9D50-4A1B-8C6E-2F0D7B6A4C32}"
        );
        assert_eq!(
            AvroProfile::Ansi.tip_id(),
            "0409:{7C0A4B9E-2D61-4F8A-9B3E-5A1D8C7F2E40}{C5A3F8D4-AE61-4B2C-9D7F-3A1E8C7B5D43}"
        );
        assert_eq!(
            AvroProfile::from_kind(WindowsProfileKind::AvroFixed),
            Some(AvroProfile::Fixed)
        );
        assert_eq!(
            AvroProfile::from_kind(WindowsProfileKind::SystemEnglish),
            None
        );
    }

    #[test]
    fn identity_filtering_matches_only_exact_avro_tuples() {
        assert_eq!(
            identify_avro_profile(
                PROFILE_TYPE_INPUT_PROCESSOR,
                0x0845,
                AVRO_CLSID,
                GUID_PHONETIC
            ),
            Some(AvroProfile::Phonetic)
        );
        assert_eq!(
            identify_avro_profile(PROFILE_TYPE_INPUT_PROCESSOR, 0x0845, AVRO_CLSID, GUID_FIXED),
            Some(AvroProfile::Fixed)
        );
        assert_eq!(
            identify_avro_profile(PROFILE_TYPE_INPUT_PROCESSOR, 0x0409, AVRO_CLSID, GUID_ANSI),
            Some(AvroProfile::Ansi)
        );
        // Another vendor's class under the same language is not ours.
        assert_eq!(
            identify_avro_profile(
                PROFILE_TYPE_INPUT_PROCESSOR,
                0x0845,
                "{11111111-2222-3333-4444-555555555555}",
                GUID_PHONETIC
            ),
            None
        );
        // Our class with an unknown profile GUID is not one of the three.
        assert_eq!(
            identify_avro_profile(
                PROFILE_TYPE_INPUT_PROCESSOR,
                0x0845,
                AVRO_CLSID,
                "{DEADBEEF-DEAD-BEEF-DEAD-BEEFDEADBEEF}"
            ),
            None
        );
        // Wrong type or wrong language under the same GUIDs is rejected.
        assert_eq!(
            identify_avro_profile(
                PROFILE_TYPE_KEYBOARD_LAYOUT,
                0x0845,
                AVRO_CLSID,
                GUID_PHONETIC
            ),
            None
        );
        assert_eq!(
            identify_avro_profile(PROFILE_TYPE_INPUT_PROCESSOR, 0x0409, AVRO_CLSID, GUID_FIXED),
            None
        );
    }

    #[test]
    fn native_us_is_recognised_only_with_the_exact_layout_identity() {
        assert!(is_native_us_profile(
            PROFILE_TYPE_KEYBOARD_LAYOUT,
            0x0409,
            ZERO_GUID,
            ZERO_GUID,
            NATIVE_US_HKL
        ));
        assert!(!is_native_us_profile(
            PROFILE_TYPE_KEYBOARD_LAYOUT,
            0x0409,
            ZERO_GUID,
            ZERO_GUID,
            0xE020_0409
        ));
        assert!(!is_native_us_profile(
            PROFILE_TYPE_INPUT_PROCESSOR,
            0x0409,
            ZERO_GUID,
            ZERO_GUID,
            NATIVE_US_HKL
        ));
        assert!(!is_native_us_profile(
            PROFILE_TYPE_KEYBOARD_LAYOUT,
            0x0845,
            ZERO_GUID,
            ZERO_GUID,
            NATIVE_US_HKL
        ));
        assert!(!is_native_us_profile(
            PROFILE_TYPE_KEYBOARD_LAYOUT,
            0x0409,
            AVRO_CLSID,
            ZERO_GUID,
            NATIVE_US_HKL
        ));
    }

    #[test]
    fn reconcile_plans_diff_enabled_and_disabled_profiles() {
        let enabled = EnabledProfilesConfig::default();
        let all_on = [
            ProfileState {
                registered: true,
                enabled: true,
            },
            ProfileState {
                registered: true,
                enabled: true,
            },
            ProfileState {
                registered: true,
                enabled: true,
            },
        ];
        assert_eq!(plan_profiles(&enabled, all_on), [ProfileAction::None; 3]);

        let partial = EnabledProfilesConfig {
            phonetic: true,
            fixed: true,
            ansi: false,
        };
        let mixed = [
            ProfileState::default(),
            ProfileState {
                registered: true,
                enabled: false,
            },
            ProfileState {
                registered: true,
                enabled: true,
            },
        ];
        assert_eq!(
            plan_profiles(&partial, mixed),
            [
                ProfileAction::Enable,
                ProfileAction::Enable,
                ProfileAction::Disable
            ]
        );
        // A profile that is neither registered nor enabled already matches
        // an off configuration; the reconcile pass still cleans its tip.
        assert_eq!(
            plan_profiles(
                &EnabledProfilesConfig {
                    phonetic: false,
                    fixed: false,
                    ansi: false,
                },
                mixed
            ),
            [
                ProfileAction::None,
                ProfileAction::Disable,
                ProfileAction::Disable
            ]
        );
        assert_eq!(
            plan_profiles(&partial, [ProfileState::default(); 3])[2],
            ProfileAction::None
        );
    }

    #[test]
    fn ansi_tip_is_visible_only_while_ansi_is_selected() {
        assert!(ansi_tip_visible(true, true));
        assert!(!ansi_tip_visible(true, false));
        assert!(!ansi_tip_visible(false, true));
        assert!(!ansi_tip_visible(false, false));
    }

    #[test]
    fn kind_availability_follows_profile_config_with_native_english_always_on() {
        let config = EnabledProfilesConfig {
            phonetic: true,
            fixed: false,
            ansi: false,
        };
        assert!(kind_is_enabled(WindowsProfileKind::SystemEnglish, &config));
        assert!(kind_is_enabled(WindowsProfileKind::AvroPhonetic, &config));
        assert!(!kind_is_enabled(WindowsProfileKind::AvroFixed, &config));
        assert!(!kind_is_enabled(WindowsProfileKind::AvroAnsi, &config));
    }
}
