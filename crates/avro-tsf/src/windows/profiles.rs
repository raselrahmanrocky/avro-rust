//! The Windows language profile registered by the text service.
//!
//! One COM class serves one TSF profile, `Avro Keyboard - Bangla`, registered
//! under Bengali (Bangladesh). The phonetic and fixed layouts remain internal
//! to the engine; Windows only sees the single Bangla profile.

use avro_ipc::WindowsProfileKind;
use windows::core::GUID;

use super::PROFILE;

/// Bengali (Bangladesh) language id.
pub(crate) const LANGID_BANGLA: u16 = 0x0845;
/// English (United States) language id, used by the native US keyboard.
pub(crate) const LANGID_ENGLISH: u16 = 0x0409;
/// The description shown in the Windows language flyout.
pub(crate) const PROFILE_DESC: &str = "Avro Keyboard - Bangla";

/// The single Bengali profile GUID.
pub(crate) const PROFILE_BANGLA: GUID = PROFILE;

/// Legacy fixed-layout profile GUID, kept only for migration cleanup.
pub(crate) const LEGACY_PROFILE_FIXED: GUID =
    GUID::from_u128(0xb4f2_e7c3_9d50_4a1b_8c6e_2f0d_7b6a_4c32);
/// Legacy ANSI output profile GUID, kept only for migration cleanup.
pub(crate) const LEGACY_PROFILE_ANSI: GUID =
    GUID::from_u128(0xc5a3_f8d4_ae61_4b2c_9d7f_3a1e_8c7b_5d43);

/// One registered profile and the metadata Windows needs for it.
#[derive(Clone, Copy)]
pub(crate) struct ProfileSpec {
    /// The IPC-facing profile kind.
    pub kind: WindowsProfileKind,
    /// The profile GUID.
    pub guid: GUID,
    /// The profile GUID in registry brace form.
    pub guid_string: &'static str,
    /// The description shown in the Windows language flyout.
    pub description: &'static str,
    /// The language id the profile belongs to.
    pub langid: u16,
}

/// An obsolete profile that must be removed from earlier installations.
#[derive(Clone, Copy)]
pub(crate) struct LegacyProfileSpec {
    /// The profile GUID.
    pub guid: GUID,
    /// The profile GUID in registry brace form.
    pub guid_string: &'static str,
    /// The language id the obsolete profile was registered under.
    pub langid: u16,
}

/// The one profile this text service registers under its class id.
pub(crate) const PROFILES: [ProfileSpec; 1] = [ProfileSpec {
    kind: WindowsProfileKind::AvroBangla,
    guid: PROFILE_BANGLA,
    guid_string: "{A3E1D6B2-8C4F-4F0A-B7D2-1E9C6A5F3B21}",
    description: PROFILE_DESC,
    langid: LANGID_BANGLA,
}];

/// Obsolete profiles from earlier releases, removed during registration and
/// uninstallation so the language flyout offers only the single Bangla profile.
pub(crate) const LEGACY_PROFILES: [LegacyProfileSpec; 2] = [
    LegacyProfileSpec {
        guid: LEGACY_PROFILE_FIXED,
        guid_string: "{B4F2E7C3-9D50-4A1B-8C6E-2F0D7B6A4C32}",
        langid: LANGID_BANGLA,
    },
    LegacyProfileSpec {
        guid: LEGACY_PROFILE_ANSI,
        guid_string: "{C5A3F8D4-AE61-4B2C-9D7F-3A1E8C7B5D43}",
        langid: LANGID_ENGLISH,
    },
];

/// The profile record for an Avro profile kind.
#[must_use]
pub(crate) fn spec_for_kind(kind: WindowsProfileKind) -> Option<&'static ProfileSpec> {
    PROFILES.iter().find(|spec| spec.kind == kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_one_bangla_profile_is_registered_with_the_required_name() {
        assert_eq!(PROFILES.len(), 1);
        let spec = &PROFILES[0];
        assert_eq!(spec.description, "Avro Keyboard - Bangla");
        assert_eq!(spec.langid, LANGID_BANGLA);
        assert!(!spec.guid_string.is_empty());
        assert_eq!(spec.kind, WindowsProfileKind::AvroBangla);
        assert_eq!(
            spec_for_kind(WindowsProfileKind::AvroBangla).map(|s| s.langid),
            Some(LANGID_BANGLA)
        );
        assert!(spec_for_kind(WindowsProfileKind::SystemEnglish).is_none());
    }

    #[test]
    fn legacy_profiles_do_not_overlap_the_active_profile() {
        for legacy in LEGACY_PROFILES {
            assert_ne!(legacy.guid, PROFILES[0].guid);
            assert_ne!(legacy.guid_string, PROFILES[0].guid_string);
        }
    }
}
