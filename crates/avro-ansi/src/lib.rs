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
//! The ANSI encodings are external `.json` documents discovered at runtime
//! (R-D63): `encoding::load_ansi_encoding_from_path` parses one, and
//! `encoding::fallback_encoding` is the compiled ANSI V2 (Bijoy Modern) table
//! used when no document is installed; the V1–V7 definitions themselves are
//! never compiled in as menu entries.
//!
//! [`to_unicode`] has nothing to delegate to yet: the Delphi unit converts one
//! way, and `clsBijoy2000ToUnicode` is a separate unit that is not ported.

#![forbid(unsafe_code)]

use std::fmt;

mod bijoy2000_table;
pub mod delphi;
pub mod encoding;
mod fallback_data;
pub mod mapping;
pub mod syllables;

pub use encoding::{
    AnsiEncodingDefinition, AnsiLoadError, Constant, DEFAULT_ENCODING, GroupKarCorrection,
    KarCorrection, Metadata, RaPhalaGroups, ReplacementRule, RfolaRule, VowelMappingConfig,
    VowelRuleConfig, fallback_encoding, is_default_encoding, load_ansi_encoding_from_path,
    load_encoding_from_json,
};

/// The compiled ANSI table built into the binary.
///
/// The named per-file encodings are discovered from disk (R-D63); this is the
/// only built-in choice, the Bijoy 2000 table the shipped app falls back to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnsiVariant {
    /// The built-in Unicode → Bijoy 2000 table.
    Bijoy2000,
}

impl AnsiVariant {
    /// The spelling used in settings and corpus files.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bijoy2000 => "bijoy2000",
        }
    }

    /// Parses the spelling used in settings and corpus files.
    pub fn parse(value: &str) -> Result<Self, AnsiError> {
        match value {
            "bijoy2000" => Ok(Self::Bijoy2000),
            other => Err(AnsiError::UnknownVariant(other.to_owned())),
        }
    }
}

/// Why a conversion could not be performed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnsiError {
    /// The reverse mapping is not ported yet.
    NotPorted,
    /// An encoding document could not be loaded.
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
        assert_eq!(
            AnsiVariant::parse(AnsiVariant::Bijoy2000.as_str()),
            Ok(AnsiVariant::Bijoy2000)
        );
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
    fn the_compiled_fallback_converts_like_the_built_in_table() {
        let fallback = encoding::fallback_encoding();
        assert_eq!(fallback.convert("আ"), "Av");
        assert_eq!(fallback.convert("চিরদিন"), "wPiw\u{0060}b");
        assert_eq!(
            fallback.convert("আমি বাংলা\u{09DF} গান গাই"),
            to_ansi("আমি বাংলা\u{09DF} গান গাই", AnsiVariant::Bijoy2000).unwrap()
        );
    }

    #[test]
    fn the_reverse_mapping_is_not_ported() {
        assert_eq!(
            to_unicode("K", AnsiVariant::Bijoy2000),
            Err(AnsiError::NotPorted)
        );
    }
}
