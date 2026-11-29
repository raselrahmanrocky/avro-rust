//! Layout model and loader (plan Appendix B, schema v1).
//!
//! Phase 0 stub: the types exist so `avro-core` can name them; nothing is
//! loaded or parsed yet. Work package 1.2 adds the JSON loader and the importer
//! for the existing `assets/*.json` and `Internal_Layout.rc`.

#![forbid(unsafe_code)]

pub mod keymap;

use std::collections::BTreeMap;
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
///
/// `keys` is keyed by the legacy layout key name — `Key_A_Normal`, `Num0`,
/// `Key_OEM1_ShiftAltGr` — because that is the vocabulary the Delphi layouts,
/// the corpus and `keymap::key_data_name` all share. The new schema of plan
/// Appendix B replaces the *file* format, not this vocabulary, while the
/// corpus is generated from the Delphi engine.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Layout {
    /// The layout identifier.
    pub id: LayoutId,
    /// The name shown in the Top Bar.
    pub name: String,
    /// The typing styles this layout supports.
    pub styles: Vec<TypingStyle>,
    /// Key name to output string, exactly as the layout file spells them.
    pub keys: BTreeMap<String, String>,
}

impl Layout {
    /// A layout with no keys, named by `id`.
    #[must_use]
    pub fn new(id: impl Into<LayoutId>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            styles: vec![TypingStyle::Modern],
            keys: BTreeMap::new(),
        }
    }

    /// Adds one key entry, replacing any entry with the same name.
    pub fn insert_key(&mut self, name: impl Into<String>, output: impl Into<String>) {
        self.keys.insert(name.into(), output.into());
    }

    /// The text this layout produces for a keystroke, if any.
    ///
    /// The name is resolved by [`keymap::key_data_name`]; a name the layout
    /// does not define gives `None`, which the caller treats as "no output"
    /// rather than as an empty replacement.
    #[must_use]
    pub fn character_for(
        &self,
        vk_code: u32,
        logical_shift: bool,
        true_shift: bool,
        alt_gr: bool,
        numpad_bangla: bool,
    ) -> Option<&str> {
        let name =
            keymap::key_data_name(vk_code, logical_shift, true_shift, alt_gr, numpad_bangla)?;
        self.keys.get(&name).map(String::as_str)
    }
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

    #[test]
    fn a_key_entry_is_reachable_through_the_keymap() {
        let mut layout = Layout::new("avro-jatiyo", "National (Jatiya)");
        layout.insert_key("Key_A_Normal", "ৃ");
        layout.insert_key("Key_A_Shift", "র");
        layout.insert_key("Key_OEM1_Shift", "(");

        assert_eq!(
            layout.character_for(keymap::vk::LETTER_A, false, false, false, false),
            Some("ৃ"),
        );
        assert_eq!(
            layout.character_for(keymap::vk::LETTER_A, true, true, false, false),
            Some("র"),
        );
        // The OEM key follows true shift, so Caps Lock alone reaches `_Normal`.
        assert_eq!(
            layout.character_for(keymap::vk::OEM_1, true, false, false, false),
            None,
        );
        assert_eq!(
            layout.character_for(keymap::vk::OEM_1, false, true, false, false),
            Some("("),
        );
    }

    #[test]
    fn a_layout_without_the_key_produces_nothing() {
        /// The `Q` key, offset from the letter base: the `vk` module names only
        /// the ranges, not every letter.
        const LETTER_Q: u32 = keymap::vk::LETTER_A + 16;

        let layout = Layout::new("avro-jatiyo", "empty");
        assert_eq!(
            layout.character_for(LETTER_Q, false, false, false, false),
            None,
        );
        // An unnamed key never reaches the map at all.
        assert_eq!(layout.character_for(0x70, false, false, false, false), None);
    }
}
