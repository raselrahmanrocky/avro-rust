//! The settings a `Session` can hot-reload at run time.
//!
//! A shell owns the config file and maps it onto [`EngineSettings`]; the core
//! stays free of files and I/O. [`Session::apply_settings`](crate::Session::apply_settings)
//! installs a new record onto the active session: layout, style, output
//! encoding, typing flags and phonetic options.

use avro_ansi::mapping::{Mapping, MappingError};
use avro_layout::{Layout, LayoutError, LayoutId, TypingStyle};

use crate::OutputMode;
use crate::dispatch;
use crate::typing::{AnsiMapping, TypingSettings};

/// How the candidate list is built for a phonetic word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SuggestionMode {
    /// Dictionary words, autocorrect and learned picks, then the phonetic row.
    #[default]
    Dictionary,
    /// Only the transliteration, the raw keys and emoji (the character-based path).
    Character,
    /// Only the transliteration (the classic char-by-char path, no popup sources).
    ClassicOnly,
}

/// The phonetic engine's options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhoneticSettings {
    /// Which sources feed the candidate list.
    pub suggestion_mode: SuggestionMode,
    /// Whether the candidate popup is shown at all.
    pub show_suggestion_window: bool,
    /// Offer the raw typed keys as a candidate.
    pub include_english: bool,
    /// Offer emoji candidates.
    pub include_emoji: bool,
    /// Read the autocorrect table.
    pub auto_correct: bool,
    /// Read the remembered pick table.
    pub remember_choice: bool,
    /// Number keys pick a candidate row.
    pub number_key_selection: bool,
    /// Arrow keys move the candidate highlight.
    pub arrow_navigation: bool,
    /// Tab moves through the candidate list.
    pub use_tab_to_browse: bool,
    /// Space commits the highlighted candidate.
    pub commit_on_space: bool,
    /// Enter commits the highlighted candidate.
    pub commit_on_enter: bool,
    /// Tab commits the highlighted candidate.
    pub commit_on_tab: bool,
}

impl Default for PhoneticSettings {
    fn default() -> Self {
        Self {
            suggestion_mode: SuggestionMode::Dictionary,
            show_suggestion_window: true,
            include_english: true,
            include_emoji: true,
            auto_correct: true,
            remember_choice: true,
            number_key_selection: true,
            arrow_navigation: true,
            use_tab_to_browse: true,
            commit_on_space: true,
            commit_on_enter: true,
            commit_on_tab: true,
        }
    }
}

/// Everything a `Session` needs to hot-reload from the shared config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineSettings {
    /// The layout id to type with.
    pub layout_id: LayoutId,
    /// The layout's display name, used when only the id is known.
    pub layout_name: String,
    /// The fixed-layout typing style (`Modern` or `Old`).
    pub style: TypingStyle,
    /// The output encoding.
    pub output_mode: OutputMode,
    /// The fixed-layout typing flags.
    pub typing: TypingSettings,
    /// The phonetic options.
    pub phonetic: PhoneticSettings,
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self {
            layout_id: LayoutId::from(dispatch::PHONETIC_LAYOUT_ID),
            layout_name: "Avro Phonetic".to_owned(),
            style: TypingStyle::Modern,
            output_mode: OutputMode::Unicode,
            typing: TypingSettings::default(),
            phonetic: PhoneticSettings::default(),
        }
    }
}

/// Why [`Session::apply_settings`](crate::Session::apply_settings) refused a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsError {
    /// The layout JSON or the style it declared is not usable.
    Layout(LayoutError),
    /// The ANSI mapping JSON is not a mapping file.
    Mapping(MappingError),
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Layout(error) => write!(formatter, "layout: {error}"),
            Self::Mapping(error) => write!(formatter, "mapping: {error}"),
        }
    }
}

impl std::error::Error for SettingsError {}

impl From<LayoutError> for SettingsError {
    fn from(error: LayoutError) -> Self {
        Self::Layout(error)
    }
}

impl From<MappingError> for SettingsError {
    fn from(error: MappingError) -> Self {
        Self::Mapping(error)
    }
}

/// Resolves the layout a settings record names.
///
/// A layout JSON wins when given; otherwise the current layout is kept when its
/// id still matches, and a fresh layout document is synthesized from the id and
/// name when it does not.
pub(crate) fn resolve_layout(
    settings: &EngineSettings,
    layout_json: Option<&str>,
    current: &Layout,
) -> Result<Layout, LayoutError> {
    if let Some(json) = layout_json {
        return avro_layout::load_json(json.as_bytes());
    }
    if current.id == settings.layout_id {
        return Ok(current.clone());
    }
    Ok(Layout::new(
        settings.layout_id.clone(),
        settings.layout_name.clone(),
    ))
}

/// Resolves the ANSI mapping a settings record names.
///
/// JSON in `ansi_mapping_json` replaces the compiled-in table; `None` is the
/// built-in Bijoy 2000 mapping.
pub(crate) fn resolve_mapping(
    ansi_mapping_json: Option<&str>,
) -> Result<AnsiMapping, MappingError> {
    match ansi_mapping_json {
        Some(json) => Ok(AnsiMapping::new(Mapping::from_json(json)?)),
        None => Ok(AnsiMapping::builtin()),
    }
}
