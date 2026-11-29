//! Unicode <-> ANSI/Bijoy (plan §5.3, work packages 1.7 and 1.8).
//!
//! Two separate concerns, which must not be merged:
//!
//! * [`to_ansi`] and [`to_unicode`] — the code-point mapping only.
//! * the stateful visual reorder and the `EraseCount` decision — an engine
//!   behaviour, ported in work package 1.7 and driven by `avro-core`.
//!
//! Phase 0 stub: no mapping table is present, so every conversion reports
//! [`AnsiError::NotPorted`].

#![forbid(unsafe_code)]

use std::fmt;

/// The ANSI mapping variants Avro ships (work package 1.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AnsiVariant {
    /// `Ansi V1`.
    #[default]
    V1,
    /// `Ansi V2`.
    V2,
    /// `Ansi V3`.
    V3,
    /// `Ansi V4`.
    V4,
    /// `Ansi V5`.
    V5,
    /// `Ansi V6`.
    V6,
    /// `Ansi V7`.
    V7,
}

impl AnsiVariant {
    /// The spelling used in settings and corpus files.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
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
    /// The mapping tables are not ported yet (Phase 0).
    NotPorted,
    /// The variant name is not one of V1–V7.
    UnknownVariant(String),
    /// The character has no ANSI counterpart in the selected variant.
    UnknownGlyph(char),
}

impl fmt::Display for AnsiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPorted => f.write_str("ANSI mapping is not ported yet (Phase 0)"),
            Self::UnknownVariant(name) => write!(f, "unknown ANSI variant `{name}`"),
            Self::UnknownGlyph(glyph) => write!(f, "no ANSI mapping for `{glyph}`"),
        }
    }
}

impl std::error::Error for AnsiError {}

/// Maps logical Unicode text to a legacy ANSI byte sequence.
///
/// This does not reorder anything: the visual reorder is an engine behaviour
/// that returns an edit, not a string transformation (plan §5.3).
pub fn to_ansi(_text: &str, _variant: AnsiVariant) -> Result<String, AnsiError> {
    Err(AnsiError::NotPorted)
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
    fn conversion_is_not_ported_yet() {
        assert_eq!(to_ansi("ক", AnsiVariant::V1), Err(AnsiError::NotPorted));
        assert_eq!(to_unicode("K", AnsiVariant::V1), Err(AnsiError::NotPorted));
    }
}
