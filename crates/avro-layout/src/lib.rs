//! Layout model, key-name resolution and the JSON layout reader.
//!
//! Ported from `clsLayout.pas` and `KeyboardLayoutLoader.pas` (work package
//! 1.2). Two pieces live here:
//!
//! * [`keymap`] — the rules of `GetCharForKey`: which layout entry a virtual
//!   key and a modifier state reach.
//! * [`load_json`] — the reader for the JSON layout schema (R-D29).
//!
//! The loader in `KeyboardLayoutLoader.pas` keeps its data in a
//! `TDictionary<string, string>` keyed by names like `Key_A_Normal`, and builds
//! that name with string concatenation for every keystroke. Here the map is
//! keyed by `(virtual key, [`Suffix`])` instead, so a keystroke resolves to a
//! layout entry without allocating (plan §11.3). The legacy names still exist —
//! in the JSON layout slots, in the corpus and in [`keymap::legacy_name`] — they
//! just are not what the key path handles.

#![forbid(unsafe_code)]

mod json;
pub mod keymap;
pub mod studio;

use std::collections::BTreeMap;
use std::fmt;

use keymap::{KeyState, Suffix};
pub use studio::{
    StudioBehaviors, StudioKeyLayer, StudioKeyMapping, StudioLayout, StudioPhonetic,
    StudioPhoneticRule, StudioSequence, StudioTriggerKeys,
};

/// Which translation engine a studio layout was built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioEngine {
    /// Fixed layout.
    #[default]
    Fixed,
    /// Phonetic layout.
    Phonetic,
}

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

/// A parsed layout.
///
/// `keys` is keyed by the virtual key and the modifier suffix, not by the
/// legacy key name, so [`character_for`](Self::character_for) never builds a
/// string. Use [`insert_legacy_key`](Self::insert_legacy_key) to add an entry
/// from a layout slot name such as `Key_A_Normal`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Layout {
    /// The layout identifier.
    pub id: LayoutId,
    /// The name shown in the Top Bar.
    pub name: String,
    /// The typing styles this layout supports.
    pub styles: Vec<TypingStyle>,
    /// Virtual key and modifier state to output string.
    pub keys: BTreeMap<(u32, Suffix), String>,
    /// Studio metadata when the layout was built with prototype-layout-studio.
    pub studio: Option<StudioLayout>,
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
            studio: None,
        }
    }

    /// Whether this layout carries studio metadata.
    #[must_use]
    pub fn is_studio(&self) -> bool {
        self.studio.is_some()
    }

    /// The studio engine when this is a studio layout.
    #[must_use]
    pub fn studio_engine(&self) -> Option<StudioEngine> {
        self.studio.as_ref().map(|studio| studio.engine)
    }

    /// Adds one key entry from its legacy name, replacing any entry in the same
    /// slot.
    ///
    /// Returns an error for a name this build does not model, so that a loader
    /// can report it instead of dropping it.
    pub fn insert_legacy_key(
        &mut self,
        name: &str,
        output: impl Into<String>,
    ) -> Result<(), LayoutError> {
        let slot = keymap::parse_legacy_name(name)
            .ok_or_else(|| LayoutError::InvalidSchema(format!("unknown key name `{name}`")))?;
        self.keys.insert(slot, output.into());
        Ok(())
    }

    /// The text this layout produces for a keystroke, if any.
    ///
    /// Allocates nothing: the lookup key is a virtual key and a [`Suffix`], both
    /// `Copy`. A slot the layout does not define gives `None`, which the caller
    /// treats as "no output" rather than as an empty replacement.
    #[must_use]
    pub fn character_for(&self, vk_code: u32, state: KeyState) -> Option<&str> {
        let suffix = keymap::suffix_for(vk_code, state)?;
        self.keys.get(&(vk_code, suffix)).map(String::as_str)
    }
}

/// Why a layout could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutError {
    /// The layout id is not known to this build.
    UnknownLayout(String),
    /// The document does not match the expected schema.
    InvalidSchema(String),
    /// The layout document declares a version this build does not read.
    UnsupportedVersion(String),
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownLayout(id) => write!(f, "unknown layout `{id}`"),
            Self::InvalidSchema(why) => write!(f, "invalid layout document: {why}"),
            Self::UnsupportedVersion(version) => write!(
                f,
                "layout version `{version}` is not supported (expected `5`)",
            ),
        }
    }
}

impl std::error::Error for LayoutError {}

/// Loads a layout from the JSON schema in [`json`] (R-D29).
pub fn load_json(document: &[u8]) -> Result<Layout, LayoutError> {
    if studio::is_studio_document(document) {
        studio::load(document)
    } else {
        json::load(document)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keymap::vk;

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
            "invalid layout document: unknown style `future`",
        );
    }

    #[test]
    fn a_key_entry_is_reachable_through_the_keymap() {
        let mut layout = Layout::new("avro-jatiyo", "National (Jatiya)");
        layout
            .insert_legacy_key("Key_A_Normal", "ৃ")
            .expect("a known name");
        layout
            .insert_legacy_key("Key_A_Shift", "র")
            .expect("a known name");
        layout
            .insert_legacy_key("Key_OEM1_Shift", "(")
            .expect("a known name");

        assert_eq!(
            layout.character_for(vk::LETTER_A, KeyState::plain()),
            Some("ৃ"),
        );
        let shift = KeyState {
            shift: true,
            ..KeyState::plain()
        };
        assert_eq!(layout.character_for(vk::LETTER_A, shift), Some("র"));

        // The OEM key follows true shift, so Caps Lock alone reaches `_Normal`.
        let caps = KeyState {
            caps_lock: true,
            ..KeyState::plain()
        };
        assert_eq!(layout.character_for(vk::OEM_1, caps), None);
        assert_eq!(layout.character_for(vk::OEM_1, shift), Some("("),);
    }

    #[test]
    fn a_layout_without_the_key_produces_nothing() {
        /// The `Q` key, offset from the letter base: the `vk` module names only
        /// the ranges, not every letter.
        const LETTER_Q: u32 = vk::LETTER_A + 16;

        let layout = Layout::new("avro-jatiyo", "empty");
        assert_eq!(layout.character_for(LETTER_Q, KeyState::plain()), None);
        // An unnamed key never reaches the map at all.
        assert_eq!(layout.character_for(0x70, KeyState::plain()), None);
    }

    #[test]
    fn an_unknown_legacy_name_is_an_error_not_a_silent_drop() {
        let mut layout = Layout::new("x", "x");
        let error = layout.insert_legacy_key("Key_F13_Normal", "x").unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid layout document: unknown key name `Key_F13_Normal`",
        );
        assert!(layout.keys.is_empty());
    }
}
