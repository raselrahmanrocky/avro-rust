//! Unicode <-> ANSI/Bijoy (plan §5.3, work packages 1.7 and 1.8).
//!
//! Two separate concerns, which must not be merged:
//!
//! * [`to_ansi`] and [`to_unicode`] — the code-point mapping only.
//! * the stateful visual reorder and the `EraseCount` decision — an engine
//!   behaviour, ported in work package 1.7 and driven by `avro-core`.
//!
//! The built-in table is the Delphi one: [`delphi`] ports the registry of
//! `clsUnicodeToBijoy2000` (MPL-2.0) and the twenty-one stages of its
//! `Convert`, and `tests/delphi_converter.rs` holds it to the bytes the real
//! converter returned for 238 captured strings. `poriborton` (OpenBangla, MIT)
//! follows the same chart but not the same choice everywhere — it differs on 16
//! of those 238 rows and panics on one of them — so it is kept only as the
//! comparison baseline in that test, not as the conversion the engine uses.
//!
//! The named variants [`AnsiVariant::V1`]–[`AnsiVariant::V7`] are **user
//! mapping files** in the shipped app (the registry stores `AnsiVersion`, the
//! unit keeps it, and the picker lists files), not built-in tables.
//! [`mapping::Mapping::from_json`] reads one, and [`delphi::convert_with`] runs
//! the converter from it; [`to_ansi`], which takes only a variant name, still
//! reports [`AnsiError::MappingFileNeeded`] because a name is not a file.
//!
//! [`to_unicode`] has nothing to delegate to yet: the Delphi unit converts one
//! way, and `clsBijoy2000ToUnicode` is a separate unit that is not ported.

#![forbid(unsafe_code)]

use std::fmt;

mod bijoy2000_table;
pub mod delphi;
pub mod mapping;

/// The ANSI mapping variants Avro ships (work package 1.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnsiVariant {
    /// The built-in Unicode → Bijoy 2000 table.
    Bijoy2000,
    /// `Ansi V1` — a user mapping file in the shipped app.
    V1,
    /// `Ansi V2` — a user mapping file in the shipped app.
    V2,
    /// `Ansi V3` — a user mapping file in the shipped app.
    V3,
    /// `Ansi V4` — a user mapping file in the shipped app.
    V4,
    /// `Ansi V5` — a user mapping file in the shipped app.
    V5,
    /// `Ansi V6` — a user mapping file in the shipped app.
    V6,
    /// `Ansi V7` — a user mapping file in the shipped app.
    V7,
}

impl AnsiVariant {
    /// The spelling used in settings and corpus files.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bijoy2000 => "bijoy2000",
            Self::V1 => "v1",
            Self::V2 => "v2",
            Self::V3 => "v3",
            Self::V4 => "v4",
            Self::V5 => "v5",
            Self::V6 => "v6",
            Self::V7 => "v7",
        }
    }

    /// Parses the spelling used in settings and corpus files.
    pub fn parse(value: &str) -> Result<Self, AnsiError> {
        match value {
            "bijoy2000" => Ok(Self::Bijoy2000),
            "v1" => Ok(Self::V1),
            "v2" => Ok(Self::V2),
            "v3" => Ok(Self::V3),
            "v4" => Ok(Self::V4),
            "v5" => Ok(Self::V5),
            "v6" => Ok(Self::V6),
            "v7" => Ok(Self::V7),
            other => Err(AnsiError::UnknownVariant(other.to_owned())),
        }
    }

    /// Whether the mapping is the built-in table rather than a user file.
    const fn is_built_in(self) -> bool {
        matches!(self, Self::Bijoy2000)
    }
}

/// Why a conversion could not be performed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnsiError {
    /// The reverse mapping is not ported yet.
    NotPorted,
    /// The variant is a user mapping file, which cannot be loaded yet.
    MappingFileNeeded(AnsiVariant),
    /// The variant name is not one this crate knows.
    UnknownVariant(String),
}

impl fmt::Display for AnsiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPorted => f.write_str("the ANSI -> Unicode mapping is not ported yet"),
            Self::MappingFileNeeded(variant) => write!(
                f,
                "ANSI variant `{}` needs a mapping file, which is not loaded yet",
                variant.as_str()
            ),
            Self::UnknownVariant(name) => write!(f, "unknown ANSI variant `{name}`"),
        }
    }
}

impl std::error::Error for AnsiError {}

/// Maps logical Unicode text to a legacy ANSI byte sequence.
///
/// This does not reorder anything the engine owns: the visual reorder is an
/// engine behaviour that returns an edit, not a string transformation (plan
/// §5.3). What it does do is the converter's own rearrangement — a pre-base kar
/// in front of its consonant, a second-half form for a conjunct — because that
/// is what `Convert` returns.
///
/// ```
/// use avro_ansi::{AnsiVariant, to_ansi};
///
/// assert_eq!(
///     to_ansi("আমি বাংলা\u{09DF} গান গাই", AnsiVariant::Bijoy2000).unwrap(),
///     "Avwg evsjvq Mvb MvB"
/// );
/// ```
pub fn to_ansi(text: &str, variant: AnsiVariant) -> Result<String, AnsiError> {
    if variant.is_built_in() {
        return Ok(delphi::convert(text));
    }
    Err(AnsiError::MappingFileNeeded(variant))
}

/// Maps a legacy ANSI byte sequence back to logical Unicode text.
pub fn to_unicode(_text: &str, _variant: AnsiVariant) -> Result<String, AnsiError> {
    Err(AnsiError::NotPorted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_round_trip_through_their_wire_spelling() {
        for variant in [
            AnsiVariant::Bijoy2000,
            AnsiVariant::V1,
            AnsiVariant::V2,
            AnsiVariant::V3,
            AnsiVariant::V4,
            AnsiVariant::V5,
            AnsiVariant::V6,
            AnsiVariant::V7,
        ] {
            assert_eq!(AnsiVariant::parse(variant.as_str()), Ok(variant));
        }
    }

    #[test]
    fn unknown_variant_names_the_input() {
        let error = AnsiVariant::parse("v9").unwrap_err();
        assert_eq!(error.to_string(), "unknown ANSI variant `v9`");
    }

    #[test]
    fn the_built_in_table_converts_to_bijoy() {
        assert_eq!(
            to_ansi("আমি বাংলা\u{09DF} গান গাই", AnsiVariant::Bijoy2000).unwrap(),
            "Avwg evsjvq Mvb MvB"
        );
    }

    #[test]
    fn digits_and_spaces_pass_through_the_built_in_table() {
        assert_eq!(
            to_ansi("১২৩ abc", AnsiVariant::Bijoy2000).unwrap(),
            "123 abc"
        );
    }

    #[test]
    fn a_named_variant_asks_for_its_mapping_file() {
        let error = to_ansi("ক", AnsiVariant::V1).unwrap_err();
        assert_eq!(error, AnsiError::MappingFileNeeded(AnsiVariant::V1));
        assert!(error.to_string().contains("mapping file"));
    }

    #[test]
    fn the_reverse_mapping_is_not_ported() {
        assert_eq!(
            to_unicode("K", AnsiVariant::Bijoy2000),
            Err(AnsiError::NotPorted)
        );
    }
}
