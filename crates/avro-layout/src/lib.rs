//! Layout model and loader (plan Appendix B, schema v1).
//!
//! Phase 0 stub: the types exist so `avro-core` can name them; nothing is
//! loaded or parsed yet. Work package 1.2 adds the JSON loader and the importer
//! for the existing `assets/*.json` and `Internal_Layout.rc`.

#![forbid(unsafe_code)]

use std::fmt;

/// Identifier of the layout Avro ships as its default: Avro Phonetic.
pub const AVRO_PHONETIC: &str = "avro-phonetic";

/// Identifier of a keyboard layout, for example `avro-phonetic`.
///
/// The identifier is the `id` field of a layout document (plan Appendix B), so
/// it is a string rather than an enum: third-party layouts are data, not code.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayoutId(String);

impl LayoutId {
    /// Creates an identifier from any string-like value.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Borrows the identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for LayoutId {
    fn default() -> Self {
        Self::new(AVRO_PHONETIC)
    }
}

impl fmt::Display for LayoutId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for LayoutId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for LayoutId {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

/// Which typing style a layout supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TypingStyle {
    /// Modern style: the buffer is appended to, never rewritten (plan §5.2).
    #[default]
    Modern,
    /// Old style: kars are buffered and backspace can toggle (plan §5.2).
    Old,
}

impl TypingStyle {
    /// The spelling used in layout and corpus files.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Modern => "modern",
            Self::Old => "old",
        }
    }

    /// Parses the spelling used in layout and corpus files.
    pub fn parse(value: &str) -> Result<Self, LayoutError> {
        match value {
            "modern" => Ok(Self::Modern),
            "old" => Ok(Self::Old),
            other => Err(LayoutError::InvalidSchema(format!(
                "unknown style `{other}`"
            ))),
        }
    }
}

/// A parsed layout document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The layout identifier.
    pub id: LayoutId,
    /// The name shown in the Top Bar.
    pub name: String,
    /// The typing styles this layout supports.
    pub styles: Vec<TypingStyle>,
}

/// Why a layout could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutError {
    /// The layout id is not known to this build.
    UnknownLayout(String),
    /// The document does not match schema v1.
    InvalidSchema(String),
    /// The loader is not ported yet (Phase 0).
    NotPorted,
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownLayout(id) => write!(f, "unknown layout `{id}`"),
            Self::InvalidSchema(why) => write!(f, "invalid layout document: {why}"),
            Self::NotPorted => f.write_str("layout loading is not ported yet (Phase 0)"),
        }
    }
}

impl std::error::Error for LayoutError {}

/// Loads a layout from its JSON document (schema v1).
pub fn load_json(_document: &[u8]) -> Result<Layout, LayoutError> {
    Err(LayoutError::NotPorted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_layout_is_avro_phonetic() {
        assert_eq!(LayoutId::default().as_str(), AVRO_PHONETIC);
        assert_eq!(LayoutId::from("avro-jatiyo").to_string(), "avro-jatiyo");
    }

    #[test]
    fn styles_round_trip_through_their_wire_spelling() {
        for style in [TypingStyle::Modern, TypingStyle::Old] {
            assert_eq!(TypingStyle::parse(style.as_str()), Ok(style));
        }
    }

    #[test]
    fn unknown_style_is_a_schema_error() {
        let error = TypingStyle::parse("future").unwrap_err();
        assert!(matches!(error, LayoutError::InvalidSchema(_)));
        assert_eq!(
            error.to_string(),
            "invalid layout document: unknown style `future`"
        );
    }

    #[test]
    fn loader_reports_the_phase_zero_stub() {
        assert_eq!(load_json(b"{}"), Err(LayoutError::NotPorted));
    }
}
