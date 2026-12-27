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
//! The named variants [`AnsiVariant::V1`]–[`AnsiVariant::V7`] are the seven
//! shipped ANSI encodings, bundled as JSON documents under
//! `assets/ansi_mappings` and read through [`encoding`] (R-D61). [`to_ansi`]
//! loads the document a variant names and converts with its tables; a shell
//! that wants the parsed definition or the raw document uses the same module.
//!
//! [`to_unicode`] has nothing to delegate to yet: the Delphi unit converts one
//! way, and `clsBijoy2000ToUnicode` is a separate unit that is not ported.

#![forbid(unsafe_code)]

use std::fmt;

mod bijoy2000_table;
pub mod delphi;
pub mod encoding;
pub mod mapping;

pub use encoding::{
    AnsiEncodingDefinition, AnsiLoadError, BUILTIN_ENCODINGS, Constant, DEFAULT_ENCODING,
    KarCorrection, Metadata, RaPhalaGroups, ReplacementRule, RfolaRule, VowelMappingConfig,
    VowelRuleConfig, ansi_encoding_index, builtin_encoding_json, load_builtin_encoding,
    load_builtin_encodings, load_encoding_from_json,
};

/// The ANSI mapping variants Avro ships (work package 1.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnsiVariant {
    /// The built-in Unicode → Bijoy 2000 table.
    Bijoy2000,
    /// `Ansi V1` — the bundled `V1 (Avro & Bijoy 2003)` document.
    V1,
    /// `Ansi V2` — the bundled `V2 (Bijoy Modern)` document.
    V2,
    /// `Ansi V3` — the bundled `V3 (STM & Soumili)` document.
    V3,
    /// `Ansi V4` — the bundled `V4 (Perfect Typist)` document.
    V4,
    /// `Ansi V5` — the bundled `V5 (SRV & Samit & TopType)` document.
    V5,
    /// `Ansi V6` — the bundled `V6 (BanglaPedia-Lekhoni)` document.
    V6,
    /// `Ansi V7` — the bundled `V7 (AdarshaLipi-Proshika)` document.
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
}

/// Why a conversion could not be performed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnsiError {
    /// The reverse mapping is not ported yet.
    NotPorted,
    /// A bundled encoding document could not be parsed (a build defect).
    Load(AnsiLoadError),
    /// The variant name is not one this crate knows.
    UnknownVariant(String),
}

impl fmt::Display for AnsiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPorted => f.write_str("the ANSI -> Unicode mapping is not ported yet"),
            Self::Load(error) => write!(f, "the ANSI encoding could not be loaded: {error}"),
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
    match variant {
        AnsiVariant::Bijoy2000 => Ok(delphi::convert(text)),
        other => {
            let definition =
                encoding::load_builtin_encoding(other.as_str()).map_err(AnsiError::Load)?;
            Ok(definition.convert(text))
        }
    }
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
    fn every_named_variant_converts_from_its_bundled_document() {
        // The seven shipped encodings are bundled app data: each variant
        // converts আ with its own document's glyph.
        for (variant, expected) in [
            (AnsiVariant::V1, "Av"),
            (AnsiVariant::V2, "Av"),
            (AnsiVariant::V3, "xy"),
            (AnsiVariant::V4, "xy"),
            (AnsiVariant::V5, "\u{00D5}\u{00B1}"),
            (AnsiVariant::V6, "Av"),
            (AnsiVariant::V7, "B"),
        ] {
            assert_eq!(
                to_ansi("আ", variant).unwrap(),
                expected,
                "{}",
                variant.as_str()
            );
        }
    }

    #[test]
    fn the_reverse_mapping_is_not_ported() {
        assert_eq!(
            to_unicode("K", AnsiVariant::Bijoy2000),
            Err(AnsiError::NotPorted)
        );
    }
}
