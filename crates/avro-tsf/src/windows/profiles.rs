//! The Windows language profiles registered by the text service.
//!
//! One COM class serves three TSF profiles so Windows can show a Bengali
//! phonetic indicator, a Bengali fixed-layout indicator and an English ANSI
//! indicator, all speaking to this DLL.

use avro_ipc::WindowsProfileKind;
use windows::core::GUID;

use super::PROFILE;

/// Bengali (Bangladesh) language id.
pub(crate) const LANGID_BANGLA: u16 = 0x0845;
/// English (United States) language id.
pub(crate) const LANGID_ENGLISH: u16 = 0x0409;

/// The phonetic Bengali profile GUID.
pub(crate) const PROFILE_PHONETIC: GUID = PROFILE;
/// The fixed-layout Bengali profile GUID.
pub(crate) const PROFILE_FIXED: GUID = GUID::from_u128(0xb4f2e7c3_9d50_4a1b_8c6e_2f0d7b6a4c32);
/// The ANSI output profile GUID, registered under en-US.
pub(crate) const PROFILE_ANSI: GUID = GUID::from_u128(0xc5a3f8d4_ae61_4b2c_9d7f_3a1e8c7b5d43);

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

/// The three profiles this text service registers under one class id.
pub(crate) const PROFILES: [ProfileSpec; 3] = [
    ProfileSpec {
        kind: WindowsProfileKind::AvroPhonetic,
        guid: PROFILE_PHONETIC,
        guid_string: "{A3E1D6B2-8C4F-4F0A-B7D2-1E9C6A5F3B21}",
        description: "Avro Keyboard - Phonetic",
        langid: LANGID_BANGLA,
    },
    ProfileSpec {
        kind: WindowsProfileKind::AvroFixed,
        guid: PROFILE_FIXED,
        guid_string: "{B4F2E7C3-9D50-4A1B-8C6E-2F0D7B6A4C32}",
        description: "Avro Keyboard - Fixed",
        langid: LANGID_BANGLA,
    },
    ProfileSpec {
        kind: WindowsProfileKind::AvroAnsi,
        guid: PROFILE_ANSI,
        guid_string: "{C5A3F8D4-AE61-4B2C-9D7F-3A1E8C7B5D43}",
        description: "Avro Keyboard - ANSI",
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
    fn every_registered_profile_has_a_unique_guid_and_string() {
        for (index, spec) in PROFILES.iter().enumerate() {
            assert!(!spec.guid_string.is_empty());
            assert!(!spec.description.is_empty());
            for other in &PROFILES[index + 1..] {
                assert_ne!(spec.guid, other.guid);
                assert_ne!(spec.guid_string, other.guid_string);
                assert_ne!(spec.kind, other.kind);
            }
        }
        assert_eq!(
            spec_for_kind(WindowsProfileKind::AvroAnsi).map(|s| s.langid),
            Some(LANGID_ENGLISH)
        );
        assert!(spec_for_kind(WindowsProfileKind::SystemEnglish).is_none());
    }
}
