//! The strongly typed Avro settings schema shared across the workspace.
//!
//! One [`AvroConfig`] holds every option the "Customize Avro Keyboard" dialog
//! shows, grouped into the seven sections of that dialog. The crate is pure
//! data: no files, no registry, no windowing toolkit, so the TSF service, the
//! low-level hook and the UI all link the same schema and cannot drift.
//!
//! The legacy settings file (`%APPDATA%\Avro\settings.json`) stored the dialog
//! as a flat `dialog` object of numeric indices. [`AvroConfig::from_settings_value`]
//! reads that shape when no typed `config` object is present yet, and
//! [`AvroConfig::to_dialog_value`] keeps the old shape in sync so a running
//! older shell still understands the file.

use std::collections::BTreeMap;

use avro_core::{EngineSettings, LayoutId, PhoneticSettings, TypingSettings, TypingStyle};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub mod ansi_mappings;
pub mod layouts;

pub use ansi_mappings::{
    AnsiMappingError, AnsiMappingImportPlan, AnsiMappingMetadata, AnsiMappingRecord,
    DEFAULT_ANSI_ENCODING, ansi_mapping_labels, ansi_mapping_records, ansi_mapping_search_dirs,
    canonical_ansi_encoding, default_ansi_mappings_dir, describe_ansi_mapping,
    discover_ansi_mappings, executable_ansi_mappings_dirs, export_ansi_mapping, find_ansi_mapping,
    import_ansi_mapping, legacy_ansi_mappings_dirs, metadata_of, plan_import_ansi_mapping,
    remove_ansi_mapping, remove_discovered_ansi_mapping, resolve_ansi_encoding_definition,
    resolve_ansi_mapping_document,
};
pub use layouts::{
    ImportPlan, LayoutFormat, LayoutInfo, LayoutRecord, SHIPPED_LAYOUTS, active_document,
    avrolayout_version, default_layouts_dir, document_by_slug, ensure_default_layouts,
    export_layout, import_layout, list_layouts, plan_import, record_by_slug, remove_layout,
    slugify,
};

/// The current typed configuration version.
pub const CONFIG_VERSION: u64 = 1;

fn default_config_version() -> u64 {
    CONFIG_VERSION
}

/// How the Top Bar's close button behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CloseAction {
    /// Hide the bar into the system tray.
    MinimizeToTray,
    /// Exit the application.
    CloseApp,
    /// Ask the user every time.
    #[default]
    AskBoth,
}

/// What appears when the application starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StartupUiMode {
    /// Show the floating Top Bar.
    TopBar,
    /// Start in the system tray only.
    SystemTray,
    /// Whatever was used last time.
    #[default]
    LastUsed,
}

/// Which Windows input backend drives typing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InputEnginePreference {
    /// TSF when it is available and focused, low-level hook otherwise.
    #[default]
    #[serde(alias = "auto_tsf_with_hook_fallback")]
    Auto,
    /// Only the Windows TSF text service.
    #[serde(alias = "force_tsf")]
    TsfOnly,
    /// Only the low-level keyboard hook.
    #[serde(alias = "force_low_level_hook")]
    HookOnly,
}

/// Backwards-compatible alias for the legacy name.
pub type InputBackendMode = InputEnginePreference;

#[allow(non_upper_case_globals)]
impl InputEnginePreference {
    /// Backwards-compatible alias for [`InputEnginePreference::Auto`].
    pub const AutoTsfWithHookFallback: Self = Self::Auto;
    /// Backwards-compatible alias for [`InputEnginePreference::TsfOnly`].
    pub const ForceTsf: Self = Self::TsfOnly;
    /// Backwards-compatible alias for [`InputEnginePreference::HookOnly`].
    pub const ForceLowLevelHook: Self = Self::HookOnly;

    /// The index of this preference in the dialog's `input_backend_mode`
    /// choice: `0` Auto, `1` TSF only, `2` hook only.
    #[must_use]
    pub const fn dialog_index(self) -> i32 {
        match self {
            Self::Auto => 0,
            Self::TsfOnly => 1,
            Self::HookOnly => 2,
        }
    }

    /// Reads the preference a dialog's `input_backend_mode` index selects.
    ///
    /// Unknown indices fall back to [`InputEnginePreference::Auto`], so a value
    /// written by a newer shell cannot make an older one pick the wrong engine.
    #[must_use]
    pub const fn from_dialog_index(index: i32) -> Self {
        match index {
            1 => Self::TsfOnly,
            2 => Self::HookOnly,
            _ => Self::Auto,
        }
    }

    /// Whether this preference installs the low-level keyboard hook.
    ///
    /// `TsfOnly` must never install it; `Auto` installs it as the fallback and
    /// `HookOnly` as the only engine.
    #[must_use]
    pub const fn hooks_enabled(self) -> bool {
        !matches!(self, Self::TsfOnly)
    }

    /// Whether this preference enables Avro's TSF language profile.
    ///
    /// `HookOnly` leaves the native US keyboard in place and must not enable or
    /// register any Avro profile. `Auto` follows the enabled-profiles set and
    /// `TsfOnly` force-enables the profile.
    #[must_use]
    pub const fn tsf_enabled(self) -> bool {
        !matches!(self, Self::HookOnly)
    }
}

/// Unified Windows input-engine and integration configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IntegrationConfig {
    /// Preferred input engine.
    pub engine_preference: InputEnginePreference,
    /// Legacy locale switching, only relevant in hook-only mode.
    pub auto_change_locale_legacy: bool,
    /// Whether the single Bangla profile is registered.
    pub single_bangla_profile: bool,
}

impl Default for IntegrationConfig {
    fn default() -> Self {
        Self {
            engine_preference: InputEnginePreference::Auto,
            auto_change_locale_legacy: false,
            single_bangla_profile: true,
        }
    }
}

/// How committed text is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    /// Logical-order Unicode Bengali.
    #[default]
    Unicode,
    /// Legacy visual-order ANSI/Bijoy.
    Ansi,
}

impl From<OutputMode> for avro_core::OutputMode {
    fn from(mode: OutputMode) -> Self {
        match mode {
            OutputMode::Unicode => Self::Unicode,
            OutputMode::Ansi => Self::Ansi,
        }
    }
}

impl From<avro_core::OutputMode> for OutputMode {
    fn from(mode: avro_core::OutputMode) -> Self {
        match mode {
            avro_core::OutputMode::Unicode => Self::Unicode,
            avro_core::OutputMode::Ansi => Self::Ansi,
        }
    }
}

/// The Top Bar and dialog theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InterfaceTheme {
    /// The original Avro look.
    #[default]
    Default,
    /// The Windows 10 style bar.
    Windows10,
    /// Light colours.
    Light,
    /// Dark colours.
    Dark,
}

/// The candidate popup's colour scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CandidateTheme {
    /// Follow the system.
    #[default]
    Auto,
    /// Light palette.
    Light,
    /// Dark palette.
    Dark,
}

/// Where the candidate popup is placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CandidatePosition {
    /// Under the text caret.
    #[default]
    FollowCaret,
    /// Near the mouse pointer.
    NearMouse,
}

/// The phonetic candidate source mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionMode {
    /// Dictionary, autocorrect and learned candidates plus the transliteration.
    #[default]
    Dictionary,
    /// Transliteration, raw keys and emoji only (character-based path).
    Character,
    /// Transliteration only (classic path).
    ClassicOnly,
}

impl From<SuggestionMode> for avro_core::SuggestionMode {
    fn from(mode: SuggestionMode) -> Self {
        match mode {
            SuggestionMode::Dictionary => Self::Dictionary,
            SuggestionMode::Character => Self::Character,
            SuggestionMode::ClassicOnly => Self::ClassicOnly,
        }
    }
}

impl From<avro_core::SuggestionMode> for SuggestionMode {
    fn from(mode: avro_core::SuggestionMode) -> Self {
        match mode {
            avro_core::SuggestionMode::Dictionary => Self::Dictionary,
            avro_core::SuggestionMode::Character => Self::Character,
            avro_core::SuggestionMode::ClassicOnly => Self::ClassicOnly,
        }
    }
}

/// The fixed layout's typing engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FixedTypingStyle {
    /// `ModernEngine`.
    #[default]
    Modern,
    /// `OldEngine` (classic / full-old-style).
    #[serde(rename = "old", alias = "full_old_style")]
    FullOldStyle,
}

#[allow(non_upper_case_globals)]
impl FixedTypingStyle {
    /// Backwards-compatible alias for [`FixedTypingStyle::FullOldStyle`].
    pub const Old: Self = Self::FullOldStyle;
}

impl From<FixedTypingStyle> for TypingStyle {
    fn from(style: FixedTypingStyle) -> Self {
        match style {
            FixedTypingStyle::Modern => Self::Modern,
            FixedTypingStyle::FullOldStyle => Self::Old,
        }
    }
}

impl From<TypingStyle> for FixedTypingStyle {
    fn from(style: TypingStyle) -> Self {
        match style {
            TypingStyle::Modern => Self::Modern,
            TypingStyle::Old => Self::Old,
        }
    }
}

/// Whether keyboard mode is remembered globally or per application window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ModeSwitchScope {
    /// One global Bangla/English state.
    #[default]
    Global,
    /// Each foreground application remembers its own state.
    PerApplication,
}

/// The Windows locale state the TIP starts in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InputLocaleBehavior {
    /// System default (English) until the toggle turns Bangla on.
    #[default]
    SysDefault,
    /// Start with Bangla active.
    Bangla,
}

/// Which ANSI mapping profile is active.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnsiMappingProfile {
    /// The compiled-in Bijoy 2000 table.
    #[default]
    BuiltIn,
    /// A custom mapping JSON document read by the shell.
    Custom {
        /// Path to the mapping JSON file.
        path: String,
    },
}

/// The `General` page options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    /// Launch Avro Keyboard when Windows starts.
    pub start_with_windows: bool,
    /// Show the splash screen at startup.
    pub show_splash_at_startup: bool,
    /// Which interface appears at startup.
    pub startup_ui_mode: StartupUiMode,
    /// Check for updates weekly.
    pub auto_check_updates_weekly: bool,
    /// Include beta updates in the update check.
    pub include_beta_updates: bool,
    /// What the Top Bar close button does.
    pub top_bar_close_action: CloseAction,
    /// Which input backend drives typing.
    pub input_backend_mode: InputBackendMode,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            start_with_windows: true,
            show_splash_at_startup: true,
            startup_ui_mode: StartupUiMode::LastUsed,
            auto_check_updates_weekly: true,
            include_beta_updates: false,
            top_bar_close_action: CloseAction::AskBoth,
            input_backend_mode: InputBackendMode::AutoTsfWithHookFallback,
        }
    }
}

/// The `Interface` page options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InterfaceConfig {
    /// The Top Bar and dialog theme.
    pub theme: InterfaceTheme,
    /// Whether the inactive Top Bar is semi-transparent.
    pub semi_transparent: bool,
    /// Transparency percentage (0 to 100).
    pub transparency_level: f32,
    /// Whether the Top Bar is shown.
    pub top_bar_visible: bool,
    /// Candidate window font family; empty means the default.
    pub candidate_font_family: String,
    /// Candidate window font size in points; zero means automatic.
    pub candidate_font_size: f32,
    /// Candidate window colour scheme.
    pub candidate_theme: CandidateTheme,
    /// Preview window font family; empty means the default.
    pub preview_font_family: String,
    /// Preview window font size in points; zero means automatic.
    pub preview_font_size: f32,
    /// Where the candidate window is placed.
    pub candidate_position: CandidatePosition,
    /// Show hotkeys on the Top Bar menu.
    pub show_hotkeys_on_menu: bool,
}

impl Default for InterfaceConfig {
    fn default() -> Self {
        Self {
            theme: InterfaceTheme::Default,
            semi_transparent: true,
            transparency_level: 80.0,
            top_bar_visible: true,
            candidate_font_family: String::new(),
            candidate_font_size: 0.0,
            candidate_theme: CandidateTheme::Auto,
            preview_font_family: String::new(),
            preview_font_size: 0.0,
            candidate_position: CandidatePosition::FollowCaret,
            show_hotkeys_on_menu: false,
        }
    }
}

/// The `Global Hotkeys` page options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    /// Toggle Bangla/English keyboard mode.
    pub toggle_keyboard_mode: String,
    /// Switch to the next fixed layout.
    pub switch_layout_next: String,
    /// Switch to the previous fixed layout.
    pub switch_layout_previous: String,
    /// Toggle Unicode/ANSI output.
    pub toggle_output_mode: String,
    /// Show or hide the Top Bar.
    pub show_hide_top_bar: String,
    /// Open the settings dialog.
    pub open_settings: String,
    /// Spell checker hotkey.
    pub spell_checker: String,
    /// Text converter hotkey.
    pub text_converter: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            toggle_keyboard_mode: "F9".to_owned(),
            switch_layout_next: "CTRL+ALT+L".to_owned(),
            switch_layout_previous: String::new(),
            toggle_output_mode: "F8".to_owned(),
            show_hide_top_bar: String::new(),
            open_settings: String::new(),
            spell_checker: "F7".to_owned(),
            text_converter: "CTRL+ALT+T".to_owned(),
        }
    }
}

/// The `Locale/Language` page options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocaleConfig {
    /// Follow the active keyboard mode with the Windows input locale.
    pub auto_change_input_locale: bool,
    /// Global or per-application keyboard mode memory.
    pub mode_switch_scope: ModeSwitchScope,
    /// Switch mode automatically when focus changes between windows.
    pub auto_switch_on_focus: bool,
    /// The locale state the TIP starts in.
    pub initial_locale_behavior: InputLocaleBehavior,
}

impl Default for LocaleConfig {
    fn default() -> Self {
        Self {
            auto_change_input_locale: false,
            mode_switch_scope: ModeSwitchScope::Global,
            auto_switch_on_focus: false,
            initial_locale_behavior: InputLocaleBehavior::SysDefault,
        }
    }
}

/// Which Avro language-bar profiles are enabled while the app runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnabledProfilesConfig {
    /// Enable `Avro Keyboard - Phonetic` under `bn-BD`.
    pub phonetic: bool,
    /// Enable `Avro Keyboard - Fixed` under `bn-BD`.
    pub fixed: bool,
    /// Enable `Avro Keyboard - ANSI` under `en-US`.
    pub ansi: bool,
}

impl Default for EnabledProfilesConfig {
    fn default() -> Self {
        Self {
            phonetic: true,
            fixed: true,
            ansi: true,
        }
    }
}

/// The `Avro Phonetic` page options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhoneticConfig {
    /// Which candidate sources are used.
    pub suggestion_mode: SuggestionMode,
    /// Show the suggestion/candidate popup window.
    pub show_suggestion_window: bool,
    /// Read dictionary suggestions.
    pub include_dictionary: bool,
    /// Read the autocorrect table.
    pub auto_correct: bool,
    /// Path to a custom autocorrect table; empty means the default table.
    pub autocorrect_table_path: Option<String>,
    /// Offer emoji/emoticon candidates.
    pub include_emoji: bool,
    /// Offer the literal English keys as a candidate.
    pub include_english: bool,
    /// Remember the last chosen candidate per prefix.
    pub remember_choice: bool,
    /// Number keys select a candidate row.
    pub number_key_selection: bool,
    /// Arrow keys move the candidate highlight.
    pub arrow_navigation: bool,
    /// Tab browses the candidate list.
    pub use_tab_to_browse: bool,
    /// Space commits the highlighted candidate.
    pub commit_on_space: bool,
    /// Enter commits the highlighted candidate.
    pub commit_on_enter: bool,
    /// Tab commits the highlighted candidate.
    pub commit_on_tab: bool,
}

impl Default for PhoneticConfig {
    fn default() -> Self {
        Self {
            suggestion_mode: SuggestionMode::Dictionary,
            show_suggestion_window: true,
            include_dictionary: true,
            auto_correct: true,
            autocorrect_table_path: None,
            include_emoji: true,
            include_english: true,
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

/// The `Fixed Layouts` page options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FixedLayoutsConfig {
    /// The active fixed layout id.
    pub layout_id: String,
    /// The active fixed layout's display name.
    pub layout_name: String,
    /// Path to a custom layout JSON document; `None` uses the built-in layout.
    pub custom_layout_path: Option<String>,
    /// Modern or full old-style typing engine.
    #[serde(rename = "style", alias = "typing_style")]
    pub typing_style: FixedTypingStyle,
    /// Old-style reph placement.
    pub old_style_reph: bool,
    /// Form independent vowels from a bare kar.
    pub auto_vowel_forming: bool,
    /// Keep the chandrabindu after the kar.
    pub fix_chandra_position: bool,
    /// The numpad produces Bengali digits.
    pub numpad_bangla: bool,
    /// Caps Lock does not shift the layout.
    pub ignore_caps_lock: bool,
    /// Shift+J types a jo-nukta.
    pub jo_nukta_shift_j: bool,
    /// Shift+backslash types a dot with a pipe.
    pub dot_with_pipe: bool,
    /// Show the active composition string with an underline in TSF-aware
    /// applications while typing in fixed layouts.
    pub tsf_inline_composition: bool,
    /// Show real-time word-prediction / candidate suggestions while typing in
    /// fixed layouts.
    pub enable_word_prediction: bool,
    /// Commit the composition automatically when Space is pressed.
    pub auto_commit_on_space: bool,
}

impl Default for FixedLayoutsConfig {
    fn default() -> Self {
        Self {
            layout_id: "avrophonetic*".to_owned(),
            layout_name: "Avro Phonetic".to_owned(),
            custom_layout_path: None,
            typing_style: FixedTypingStyle::Modern,
            old_style_reph: true,
            auto_vowel_forming: true,
            fix_chandra_position: true,
            numpad_bangla: true,
            ignore_caps_lock: true,
            jo_nukta_shift_j: true,
            dot_with_pipe: false,
            tsf_inline_composition: true,
            enable_word_prediction: true,
            auto_commit_on_space: true,
        }
    }
}

/// The `Global Output` page options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputConfig {
    /// Unicode or ANSI output.
    pub output_mode: OutputMode,
    /// The ANSI mapping profile.
    pub ansi_mapping: AnsiMappingProfile,
    /// The selected ANSI encoding's menu label: the file stem of a discovered
    /// mapping file, or `Default` for the compiled fallback (R-D63).
    pub ansi_encoding: String,
    /// Warn before switching to ANSI output.
    pub warn_on_ansi_switch: bool,
    /// Ctrl+Alt+V toggles Bangla Unicode mode.
    pub ctrl_alt_v_unicode: bool,
    /// Ctrl+Alt+B toggles Bangla ANSI mode.
    pub ctrl_alt_b_ansi: bool,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            output_mode: OutputMode::Unicode,
            ansi_mapping: AnsiMappingProfile::BuiltIn,
            ansi_encoding: DEFAULT_ANSI_ENCODING.to_owned(),
            warn_on_ansi_switch: false,
            ctrl_alt_v_unicode: true,
            ctrl_alt_b_ansi: true,
        }
    }
}

/// The complete typed settings record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AvroConfig {
    /// Monotonic configuration version, bumped on every Apply/Ok.
    #[serde(default = "default_config_version")]
    pub config_version: u64,
    /// The `General` page.
    pub general: GeneralConfig,
    /// Unified Windows input-engine and integration settings.
    #[serde(default)]
    pub integration: IntegrationConfig,
    /// The `Interface` page.
    pub interface: InterfaceConfig,
    /// The `Global Hotkeys` page.
    pub hotkeys: HotkeyConfig,
    /// The `Locale/Language` page.
    pub locale: LocaleConfig,
    /// The language-bar profiles enabled while the app runs.
    pub enabled_profiles: EnabledProfilesConfig,
    /// The `Avro Phonetic` page.
    pub phonetic: PhoneticConfig,
    /// The `Fixed Layouts` page.
    pub fixed_layouts: FixedLayoutsConfig,
    /// The `Global Output` page.
    pub output: OutputConfig,
}

impl Default for AvroConfig {
    fn default() -> Self {
        Self {
            config_version: CONFIG_VERSION,
            general: GeneralConfig::default(),
            integration: IntegrationConfig::default(),
            interface: InterfaceConfig::default(),
            hotkeys: HotkeyConfig::default(),
            locale: LocaleConfig::default(),
            enabled_profiles: EnabledProfilesConfig::default(),
            phonetic: PhoneticConfig::default(),
            fixed_layouts: FixedLayoutsConfig::default(),
            output: OutputConfig::default(),
        }
    }
}

/// One validation problem, naming the field that caused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigIssue {
    /// The dotted field path (for example `hotkeys.toggle_keyboard_mode`).
    pub field: &'static str,
    /// What is wrong with it.
    pub message: String,
}

/// All validation problems of a settings record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    /// The problems found, in validation order.
    pub issues: Vec<ConfigIssue>,
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (index, issue) in self.issues.iter().enumerate() {
            if index > 0 {
                formatter.write_str("; ")?;
            }
            write!(formatter, "{}: {}", issue.field, issue.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for ConfigError {}

/// Why a hotkey binding could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyError {
    /// The binding is empty.
    Empty,
    /// A `+` with nothing on one side of it.
    EmptyPart,
    /// A modifier name this parser does not know.
    UnknownModifier(String),
    /// The same modifier appears twice.
    DuplicateModifier(String),
    /// There is no key after the modifiers.
    MissingKey,
}

impl std::fmt::Display for HotkeyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => formatter.write_str("hotkey is empty"),
            Self::EmptyPart => formatter.write_str("hotkey has an empty part"),
            Self::UnknownModifier(name) => write!(formatter, "unknown modifier `{name}`"),
            Self::DuplicateModifier(name) => write!(formatter, "modifier `{name}` repeated"),
            Self::MissingKey => formatter.write_str("hotkey has no key"),
        }
    }
}

/// A parsed hotkey: modifiers as sorted prefixes and the key name in caps.
/// Returns the shipped layout document for an id or display name.
///
/// Both the legacy fixtures and the prototype-layout-studio presets are
/// embedded at compile time. Studio presets are matched by their schema id or
/// display name; a legacy id wins when it names a different document, so
/// existing profiles keep resolving to the layout they were saved with.
#[must_use]
pub fn shipped_layout_document(id: &str) -> Option<&'static str> {
    let trimmed = id.trim();
    if trimmed == "bijoy-layout" {
        return Some(include_str!(
            "../../../tests/fixtures/studio/bijoy-layout.json"
        ));
    }
    if trimmed.eq_ignore_ascii_case("Bijoy Layout") {
        return Some(include_str!(
            "../../../tests/fixtures/bijoy-layout.layout.json"
        ));
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "avro easy" | "avro-easy" => Some(include_str!(
            "../../../tests/fixtures/avro-easy.layout.json"
        )),
        "bornona" => Some(include_str!("../../../tests/fixtures/bornona.layout.json")),
        "kyo arabic easy (arabic phonetic)" | "kyo-arabic" => Some(include_str!(
            "../../../tests/fixtures/kyo-arabic.layout.json"
        )),
        "munir optima (uni)" | "munir-optima" => Some(include_str!(
            "../../../tests/fixtures/munir-optima.layout.json"
        )),
        "national (jatiya)" | "national-jatiya" | "avro-jatiyo" => Some(include_str!(
            "../../../tests/fixtures/national-jatiya.layout.json"
        )),
        "probhat" => Some(include_str!("../../../tests/fixtures/probhat.layout.json")),

        "avro-easy-modern" | "avro_easy" => Some(include_str!(
            "../../../tests/fixtures/studio/avro-easy.json"
        )),
        "borno-fixed-modern" | "borno" => {
            Some(include_str!("../../../tests/fixtures/studio/borno.json"))
        }
        "jatiya-modern" | "jatiya" => {
            Some(include_str!("../../../tests/fixtures/studio/jatiya.json"))
        }
        "munir-optima-modern" | "munir optima" | "munir_optima" => Some(include_str!(
            "../../../tests/fixtures/studio/munir-optima.json"
        )),
        "probhat-modern" => Some(include_str!("../../../tests/fixtures/studio/probhat.json")),
        "unibijoy-modern" | "unibijoy" => {
            Some(include_str!("../../../tests/fixtures/studio/unibijoy.json"))
        }
        "avro-phonetic-official" | "avro phonetic (official)" | "avro phonetic (avro-rust)" => {
            Some(include_str!(
                "../../../tests/fixtures/studio/avro-phonetic-official.json"
            ))
        }
        "avro-phonetic-kontho" | "avro phonetic (kontho)" => Some(include_str!(
            "../../../tests/fixtures/studio/avro-phonetic-kontho.json"
        )),
        _ => None,
    }
}

fn parse_hotkey(binding: &str) -> Result<String, HotkeyError> {
    let trimmed = binding.trim();
    if trimmed.is_empty() {
        return Err(HotkeyError::Empty);
    }
    let parts: Vec<&str> = trimmed.split('+').collect();
    let mut modifiers: Vec<&'static str> = Vec::new();
    let mut key: Option<String> = None;
    for (index, part) in parts.iter().enumerate() {
        let token = part.trim();
        if token.is_empty() {
            return Err(HotkeyError::EmptyPart);
        }
        let is_last = index + 1 == parts.len();
        let upper = token.to_ascii_uppercase();
        let modifier = match upper.as_str() {
            "CTRL" | "CONTROL" => Some("CTRL"),
            "ALT" => Some("ALT"),
            "SHIFT" => Some("SHIFT"),
            "WIN" | "WINDOWS" => Some("WIN"),
            _ => None,
        };
        if let Some(modifier) = modifier
            && !is_last
        {
            if modifiers.contains(&modifier) {
                return Err(HotkeyError::DuplicateModifier(modifier.to_owned()));
            }
            modifiers.push(modifier);
            continue;
        }
        if !is_last {
            return Err(HotkeyError::UnknownModifier(token.to_owned()));
        }
        key = Some(upper);
    }
    let Some(key) = key else {
        return Err(HotkeyError::MissingKey);
    };
    // A stable order makes two spellings of the same chord compare equal.
    modifiers.sort_unstable_by_key(|modifier| match *modifier {
        "CTRL" => 0,
        "ALT" => 1,
        "SHIFT" => 2,
        _ => 3,
    });
    let mut parts_out: Vec<String> = modifiers.iter().map(|m| (*m).to_owned()).collect();
    parts_out.push(key);
    Ok(parts_out.join("+"))
}

/// Canonicalizes a hotkey binding (`ctrl+alt+l` → `CTRL+ALT+L`).
///
/// # Errors
///
/// [`HotkeyError`] when the binding is empty or malformed.
pub fn canonical_hotkey(binding: &str) -> Result<String, HotkeyError> {
    parse_hotkey(binding)
}

fn push_issue(issues: &mut Vec<ConfigIssue>, field: &'static str, message: impl Into<String>) {
    issues.push(ConfigIssue {
        field,
        message: message.into(),
    });
}

fn enabled_profiles_from_dialog(
    dialog: &Value,
    defaults: EnabledProfilesConfig,
) -> EnabledProfilesConfig {
    let nested = dialog.get("enabled_profiles").and_then(Value::as_object);
    let enabled = |key: &str, fallback: bool| {
        nested
            .and_then(|profiles| profiles.get(key))
            .and_then(Value::as_bool)
            .unwrap_or(fallback)
    };
    EnabledProfilesConfig {
        phonetic: enabled("phonetic", defaults.phonetic),
        fixed: enabled("fixed", defaults.fixed),
        ansi: enabled("ansi", defaults.ansi),
    }
}

impl AvroConfig {
    /// Parses a JSON configuration document.
    ///
    /// # Errors
    ///
    /// The `serde_json` error when the text is not a valid configuration.
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    /// Serializes the configuration as pretty JSON.
    ///
    /// # Errors
    ///
    /// The `serde_json` error when the value cannot be serialized.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Validates ranges, paths and hotkey conflicts.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] listing every problem found.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let mut issues = Vec::new();
        if !self.interface.transparency_level.is_finite()
            || !(0.0..=100.0).contains(&self.interface.transparency_level)
        {
            push_issue(
                &mut issues,
                "interface.transparency_level",
                "must be between 0 and 100",
            );
        }
        if !self.interface.candidate_font_size.is_finite()
            || !(0.0..=200.0).contains(&self.interface.candidate_font_size)
        {
            push_issue(
                &mut issues,
                "interface.candidate_font_size",
                "must be between 0 and 200",
            );
        }
        if !self.interface.preview_font_size.is_finite()
            || !(0.0..=200.0).contains(&self.interface.preview_font_size)
        {
            push_issue(
                &mut issues,
                "interface.preview_font_size",
                "must be between 0 and 200",
            );
        }
        if self.fixed_layouts.layout_id.trim().is_empty() {
            push_issue(&mut issues, "fixed_layouts.layout_id", "must not be empty");
        }
        for (field, path) in [
            (
                "fixed_layouts.custom_layout_path",
                &self.fixed_layouts.custom_layout_path,
            ),
            (
                "phonetic.autocorrect_table_path",
                &self.phonetic.autocorrect_table_path,
            ),
        ] {
            if let Some(path) = path
                && path.trim().is_empty()
            {
                push_issue(&mut issues, field, "must not be empty when set");
            }
        }
        if let AnsiMappingProfile::Custom { path } = &self.output.ansi_mapping
            && path.trim().is_empty()
        {
            push_issue(
                &mut issues,
                "output.ansi_mapping.path",
                "custom mapping needs a path",
            );
        }
        if self.output.ansi_encoding.trim().is_empty() {
            push_issue(&mut issues, "output.ansi_encoding", "must not be empty");
        }
        let bindings: [(&'static str, &str); 8] = [
            (
                "hotkeys.toggle_keyboard_mode",
                &self.hotkeys.toggle_keyboard_mode,
            ),
            (
                "hotkeys.switch_layout_next",
                &self.hotkeys.switch_layout_next,
            ),
            (
                "hotkeys.switch_layout_previous",
                &self.hotkeys.switch_layout_previous,
            ),
            (
                "hotkeys.toggle_output_mode",
                &self.hotkeys.toggle_output_mode,
            ),
            ("hotkeys.show_hide_top_bar", &self.hotkeys.show_hide_top_bar),
            ("hotkeys.open_settings", &self.hotkeys.open_settings),
            ("hotkeys.spell_checker", &self.hotkeys.spell_checker),
            ("hotkeys.text_converter", &self.hotkeys.text_converter),
        ];
        let mut seen: BTreeMap<String, &'static str> = BTreeMap::new();
        for (field, binding) in bindings {
            if binding.trim().is_empty() {
                continue;
            }
            match parse_hotkey(binding) {
                Ok(canonical) => {
                    if let Some(previous) = seen.insert(canonical.clone(), field) {
                        push_issue(
                            &mut issues,
                            field,
                            format!("`{canonical}` is already bound to {previous}"),
                        );
                    }
                }
                Err(error) => push_issue(&mut issues, field, error.to_string()),
            }
        }
        if issues.is_empty() {
            Ok(())
        } else {
            Err(ConfigError { issues })
        }
    }

    /// Maps the record onto the core's [`EngineSettings`].
    #[must_use]
    pub fn engine_settings(&self) -> EngineSettings {
        EngineSettings {
            layout_id: LayoutId::from(self.fixed_layouts.layout_id.as_str()),
            layout_name: self.fixed_layouts.layout_name.clone(),
            style: self.fixed_layouts.typing_style.into(),
            output_mode: self.output.output_mode.into(),
            typing: TypingSettings {
                vowel_formatting: self.fixed_layouts.auto_vowel_forming,
                fix_chandra: self.fixed_layouts.fix_chandra_position,
                old_style_reph: self.fixed_layouts.old_style_reph,
                numpad_bangla: self.fixed_layouts.numpad_bangla,
                ignore_caps_lock: self.fixed_layouts.ignore_caps_lock,
            },
            phonetic: PhoneticSettings {
                suggestion_mode: self.phonetic.suggestion_mode.into(),
                show_suggestion_window: self.phonetic.show_suggestion_window,
                include_english: self.phonetic.include_english,
                include_emoji: self.phonetic.include_emoji,
                auto_correct: self.phonetic.auto_correct,
                remember_choice: self.phonetic.remember_choice,
                number_key_selection: self.phonetic.number_key_selection,
                arrow_navigation: self.phonetic.arrow_navigation,
                use_tab_to_browse: self.phonetic.use_tab_to_browse,
                commit_on_space: self.phonetic.commit_on_space,
                commit_on_enter: self.phonetic.commit_on_enter,
                commit_on_tab: self.phonetic.commit_on_tab,
            },
        }
    }

    /// The fixed-layout JSON document selected by the configuration.
    ///
    /// A custom path wins when set and readable; next comes the matching file
    /// in the layouts folder (`%APPDATA%\Avro\layouts`); otherwise a shipped
    /// layout is returned from the documents embedded in this crate. `None`
    /// means the selected id is not known or its file could not be read, in
    /// which case the session keeps its current table.
    #[must_use]
    pub fn fixed_layout_document(&self) -> Option<String> {
        let layouts = &self.fixed_layouts;
        if let Some(path) = &layouts.custom_layout_path
            && !path.trim().is_empty()
        {
            return std::fs::read_to_string(path).ok();
        }
        if let Some(dir) = default_layouts_dir()
            && let Some(document) = active_document(&dir, &layouts.layout_id, &layouts.layout_name)
        {
            return Some(document);
        }
        shipped_layout_document(&layouts.layout_id).map(str::to_owned)
    }

    /// The JSON document of the selected ANSI encoding.
    ///
    /// An explicit legacy [`AnsiMappingProfile::Custom`] path wins when it is
    /// readable. Otherwise the label in [`OutputConfig::ansi_encoding`] is
    /// matched against the mapping files discovered in the local mapping
    /// folders (R-D63). `None` means the selection is the compiled `Default`
    /// fallback or no file matches; the session then uses the built-in Bijoy
    /// Modern table.
    #[must_use]
    pub fn ansi_mapping_document(&self) -> Option<String> {
        self.ansi_mapping_document_in(None)
    }

    /// [`AvroConfig::ansi_mapping_document`] with the search folders named
    /// explicitly. `None` scans [`ansi_mapping_search_dirs`] (the profile
    /// folder, the executable's mapping folders and the legacy folders).
    #[must_use]
    pub fn ansi_mapping_document_in(&self, dirs: Option<&[std::path::PathBuf]>) -> Option<String> {
        if let AnsiMappingProfile::Custom { path } = &self.output.ansi_mapping
            && !path.trim().is_empty()
            && let Ok(document) = std::fs::read_to_string(path)
        {
            return Some(document);
        }
        resolve_ansi_mapping_document(dirs, &self.output.ansi_encoding)
    }

    /// The parsed ANSI encoding definition the selection names.
    ///
    /// A discovered mapping file is loaded through
    /// `load_ansi_encoding_from_path`; the `Default` selection, an empty
    /// mapping folder or a label with no matching file all return the compiled
    /// fallback `fallback_encoding()`, so ANSI output never breaks because a
    /// proprietary file is missing.
    #[must_use]
    pub fn ansi_encoding_definition(&self) -> avro_core::ansi::AnsiEncodingDefinition {
        if let AnsiMappingProfile::Custom { path } = &self.output.ansi_mapping
            && !path.trim().is_empty()
            && let Ok(definition) = avro_core::ansi::load_ansi_encoding_from_path(path)
        {
            return definition;
        }
        resolve_ansi_encoding_definition(None, &self.output.ansi_encoding)
    }

    /// Updates the fields the settings dialog edits, keeping typed fields the
    /// dialog does not expose.
    ///
    /// The dialog has no layout chooser, font controls, custom ANSI mapping
    /// path or extra hotkey bindings, so a save from the dialog must not reset
    /// them to defaults. Only fields present in the dialog object are changed.
    pub fn apply_dialog(&mut self, dialog: &Value) {
        let mapped = Self::from_dialog_value(dialog);
        let interface = InterfaceConfig {
            theme: mapped.interface.theme,
            semi_transparent: mapped.interface.semi_transparent,
            transparency_level: mapped.interface.transparency_level,
            show_hotkeys_on_menu: mapped.interface.show_hotkeys_on_menu,
            ..self.interface.clone()
        };
        let hotkeys = HotkeyConfig {
            toggle_keyboard_mode: mapped.hotkeys.toggle_keyboard_mode,
            switch_layout_next: mapped.hotkeys.switch_layout_next,
            toggle_output_mode: mapped.hotkeys.toggle_output_mode,
            spell_checker: mapped.hotkeys.spell_checker,
            text_converter: mapped.hotkeys.text_converter,
            ..self.hotkeys.clone()
        };
        let locale = LocaleConfig {
            auto_change_input_locale: mapped.locale.auto_change_input_locale,
            mode_switch_scope: mapped.locale.mode_switch_scope,
            ..self.locale.clone()
        };
        let phonetic = PhoneticConfig {
            suggestion_mode: mapped.phonetic.suggestion_mode,
            show_suggestion_window: mapped.phonetic.show_suggestion_window,
            auto_correct: mapped.phonetic.auto_correct,
            remember_choice: mapped.phonetic.remember_choice,
            use_tab_to_browse: mapped.phonetic.use_tab_to_browse,
            ..self.phonetic.clone()
        };
        let fixed_layouts = FixedLayoutsConfig {
            typing_style: mapped.fixed_layouts.typing_style,
            old_style_reph: mapped.fixed_layouts.old_style_reph,
            auto_vowel_forming: mapped.fixed_layouts.auto_vowel_forming,
            fix_chandra_position: mapped.fixed_layouts.fix_chandra_position,
            numpad_bangla: mapped.fixed_layouts.numpad_bangla,
            ignore_caps_lock: mapped.fixed_layouts.ignore_caps_lock,
            jo_nukta_shift_j: mapped.fixed_layouts.jo_nukta_shift_j,
            dot_with_pipe: mapped.fixed_layouts.dot_with_pipe,
            tsf_inline_composition: mapped.fixed_layouts.tsf_inline_composition,
            enable_word_prediction: mapped.fixed_layouts.enable_word_prediction,
            auto_commit_on_space: mapped.fixed_layouts.auto_commit_on_space,
            ..self.fixed_layouts.clone()
        };
        let output = OutputConfig {
            output_mode: mapped.output.output_mode,
            ansi_encoding: mapped.output.ansi_encoding,
            warn_on_ansi_switch: mapped.output.warn_on_ansi_switch,
            ctrl_alt_v_unicode: mapped.output.ctrl_alt_v_unicode,
            ctrl_alt_b_ansi: mapped.output.ctrl_alt_b_ansi,
            ..self.output.clone()
        };
        self.general = mapped.general;
        self.integration = mapped.integration;
        self.interface = interface;
        self.hotkeys = hotkeys;
        self.locale = locale;
        self.enabled_profiles = mapped.enabled_profiles;
        self.phonetic = phonetic;
        self.fixed_layouts = fixed_layouts;
        self.output = output;
    }

    /// Reads a typed `config` object from a settings root, or migrates the
    /// legacy flat `dialog` object when there is no typed one yet.
    ///
    /// # Errors
    ///
    /// The `serde_json` error when a present `config` object is malformed.
    pub fn from_settings_value(root: &Value) -> Result<Self, serde_json::Error> {
        if let Some(config) = root.get("config")
            && !config.is_null()
        {
            // A profile written before the label existed only carried an index
            // into a list that no longer exists; the serde default ("Default")
            // applies, and the selection matches whatever files are discovered.
            let mut parsed: Self = serde_json::from_value(config.clone())?;
            if config.get("integration").is_none() {
                parsed.integration.engine_preference = parsed.general.input_backend_mode;
                parsed.integration.auto_change_locale_legacy =
                    parsed.locale.auto_change_input_locale;
                parsed.integration.single_bangla_profile = parsed.enabled_profiles.phonetic
                    || parsed.enabled_profiles.fixed
                    || parsed.enabled_profiles.ansi;
            }
            return Ok(parsed);
        }
        let dialog = root.get("dialog").unwrap_or(&Value::Null);
        Ok(Self::from_dialog_value(dialog))
    }

    /// Builds a configuration from the legacy flat `dialog` object.
    #[must_use]
    pub fn from_dialog_value(dialog: &Value) -> Self {
        let defaults = Self::default();
        let boolean = |key: &str, fallback: bool| {
            dialog.get(key).and_then(Value::as_bool).unwrap_or(fallback)
        };
        let index =
            |key: &str, fallback: i64| dialog.get(key).and_then(Value::as_i64).unwrap_or(fallback);
        let number = |key: &str, fallback: f32| {
            dialog
                .get(key)
                .and_then(Value::as_f64)
                .map_or(fallback, |value| value as f32)
        };
        let text = |key: &str, fallback: &str| {
            dialog
                .get(key)
                .and_then(Value::as_str)
                .map_or_else(|| fallback.to_owned(), str::to_owned)
        };
        let ansi_encoding = match dialog.get("ansi_encoding") {
            Some(Value::String(label)) if !label.trim().is_empty() => label.trim().to_owned(),
            // A numeric index belonged to a static list this build no longer
            // has; the safe value is the compiled Default table.
            _ => DEFAULT_ANSI_ENCODING.to_owned(),
        };
        let ansi_encoding = canonical_ansi_encoding(&ansi_encoding);
        let enabled_profiles = enabled_profiles_from_dialog(dialog, defaults.enabled_profiles);
        let input_backend_mode = InputEnginePreference::from_dialog_index(
            i32::try_from(index("input_backend_mode", 0)).unwrap_or(0),
        );
        Self {
            config_version: CONFIG_VERSION,
            general: GeneralConfig {
                start_with_windows: boolean(
                    "start_with_windows",
                    defaults.general.start_with_windows,
                ),
                show_splash_at_startup: boolean(
                    "show_splash_at_startup",
                    defaults.general.show_splash_at_startup,
                ),
                startup_ui_mode: match index("startup_run_mode", 2) {
                    0 => StartupUiMode::TopBar,
                    1 => StartupUiMode::SystemTray,
                    _ => StartupUiMode::LastUsed,
                },
                auto_check_updates_weekly: boolean(
                    "auto_check_updates",
                    defaults.general.auto_check_updates_weekly,
                ),
                include_beta_updates: boolean(
                    "include_beta_updates",
                    defaults.general.include_beta_updates,
                ),
                top_bar_close_action: match index("close_button_mode", 2) {
                    0 => CloseAction::MinimizeToTray,
                    1 => CloseAction::CloseApp,
                    _ => CloseAction::AskBoth,
                },
                input_backend_mode,
            },
            integration: IntegrationConfig {
                engine_preference: input_backend_mode,
                auto_change_locale_legacy: boolean(
                    "auto_change_input_locale",
                    defaults.locale.auto_change_input_locale,
                ),
                single_bangla_profile: enabled_profiles.phonetic
                    || enabled_profiles.fixed
                    || enabled_profiles.ansi,
            },
            interface: InterfaceConfig {
                theme: match index("selected_theme_idx", 0) {
                    1 => InterfaceTheme::Windows10,
                    2 => InterfaceTheme::Light,
                    3 => InterfaceTheme::Dark,
                    _ => InterfaceTheme::Default,
                },
                semi_transparent: boolean("semi_transparent", defaults.interface.semi_transparent),
                transparency_level: number(
                    "transparency_level",
                    defaults.interface.transparency_level,
                ),
                top_bar_visible: defaults.interface.top_bar_visible,
                candidate_font_family: defaults.interface.candidate_font_family.clone(),
                candidate_font_size: defaults.interface.candidate_font_size,
                candidate_theme: defaults.interface.candidate_theme,
                preview_font_family: defaults.interface.preview_font_family.clone(),
                preview_font_size: defaults.interface.preview_font_size,
                candidate_position: defaults.interface.candidate_position,
                show_hotkeys_on_menu: boolean(
                    "show_hotkeys_on_menu",
                    defaults.interface.show_hotkeys_on_menu,
                ),
            },
            hotkeys: HotkeyConfig {
                toggle_keyboard_mode: text(
                    "hotkey_mode_switch",
                    &defaults.hotkeys.toggle_keyboard_mode,
                ),
                switch_layout_next: text(
                    "hotkey_layout_switcher",
                    &defaults.hotkeys.switch_layout_next,
                ),
                switch_layout_previous: defaults.hotkeys.switch_layout_previous.clone(),
                toggle_output_mode: text(
                    "hotkey_output_toggle",
                    &defaults.hotkeys.toggle_output_mode,
                ),
                show_hide_top_bar: defaults.hotkeys.show_hide_top_bar.clone(),
                open_settings: defaults.hotkeys.open_settings.clone(),
                spell_checker: text("hotkey_spell_checker", &defaults.hotkeys.spell_checker),
                text_converter: text("hotkey_text_converter", &defaults.hotkeys.text_converter),
            },
            locale: LocaleConfig {
                auto_change_input_locale: boolean(
                    "auto_change_input_locale",
                    defaults.locale.auto_change_input_locale,
                ),
                mode_switch_scope: match index("mode_switch_scope_idx", 0) {
                    1 => ModeSwitchScope::PerApplication,
                    _ => ModeSwitchScope::Global,
                },
                auto_switch_on_focus: defaults.locale.auto_switch_on_focus,
                initial_locale_behavior: defaults.locale.initial_locale_behavior,
            },
            enabled_profiles: enabled_profiles_from_dialog(dialog, defaults.enabled_profiles),
            phonetic: PhoneticConfig {
                suggestion_mode: match index("phonetic_suggestion_mode", 0) {
                    1 => SuggestionMode::Character,
                    2 => SuggestionMode::ClassicOnly,
                    _ => SuggestionMode::Dictionary,
                },
                show_suggestion_window: boolean(
                    "show_preview_window",
                    defaults.phonetic.show_suggestion_window,
                ),
                include_dictionary: defaults.phonetic.include_dictionary,
                auto_correct: boolean("enable_auto_correct", defaults.phonetic.auto_correct),
                autocorrect_table_path: defaults.phonetic.autocorrect_table_path.clone(),
                include_emoji: defaults.phonetic.include_emoji,
                include_english: defaults.phonetic.include_english,
                remember_choice: boolean("remember_choice", defaults.phonetic.remember_choice),
                number_key_selection: defaults.phonetic.number_key_selection,
                arrow_navigation: defaults.phonetic.arrow_navigation,
                use_tab_to_browse: boolean(
                    "use_tab_to_browse",
                    defaults.phonetic.use_tab_to_browse,
                ),
                commit_on_space: defaults.phonetic.commit_on_space,
                commit_on_enter: defaults.phonetic.commit_on_enter,
                commit_on_tab: defaults.phonetic.commit_on_tab,
            },
            fixed_layouts: FixedLayoutsConfig {
                layout_id: defaults.fixed_layouts.layout_id.clone(),
                layout_name: defaults.fixed_layouts.layout_name.clone(),
                custom_layout_path: defaults.fixed_layouts.custom_layout_path.clone(),
                typing_style: match index("fixed_typing_style", 0) {
                    1 => FixedTypingStyle::FullOldStyle,
                    _ => FixedTypingStyle::Modern,
                },
                old_style_reph: boolean(
                    "enable_old_style_reph",
                    defaults.fixed_layouts.old_style_reph,
                ),
                auto_vowel_forming: boolean(
                    "enable_auto_vowel_forming",
                    defaults.fixed_layouts.auto_vowel_forming,
                ),
                fix_chandra_position: boolean(
                    "auto_fix_chandra_position",
                    defaults.fixed_layouts.fix_chandra_position,
                ),
                numpad_bangla: boolean(
                    "enable_bangla_in_numpad",
                    defaults.fixed_layouts.numpad_bangla,
                ),
                ignore_caps_lock: boolean(
                    "ignore_caps_lock",
                    defaults.fixed_layouts.ignore_caps_lock,
                ),
                jo_nukta_shift_j: boolean(
                    "type_jo_nukta_shift_j",
                    defaults.fixed_layouts.jo_nukta_shift_j,
                ),
                dot_with_pipe: boolean("type_dot_with_pipe", defaults.fixed_layouts.dot_with_pipe),
                tsf_inline_composition: boolean(
                    "enable_tsf_inline_composition",
                    defaults.fixed_layouts.tsf_inline_composition,
                ),
                enable_word_prediction: boolean(
                    "enable_fixed_word_prediction",
                    defaults.fixed_layouts.enable_word_prediction,
                ),
                auto_commit_on_space: boolean(
                    "auto_commit_on_space",
                    defaults.fixed_layouts.auto_commit_on_space,
                ),
            },
            output: OutputConfig {
                output_mode: if boolean("output_as_ansi", false) {
                    OutputMode::Ansi
                } else {
                    OutputMode::Unicode
                },
                ansi_mapping: AnsiMappingProfile::BuiltIn,
                ansi_encoding,
                warn_on_ansi_switch: boolean(
                    "show_ansi_warning",
                    defaults.output.warn_on_ansi_switch,
                ),
                ctrl_alt_v_unicode: boolean(
                    "enable_ctrl_alt_v_unicode",
                    defaults.output.ctrl_alt_v_unicode,
                ),
                ctrl_alt_b_ansi: boolean("enable_ctrl_alt_b_ansi", defaults.output.ctrl_alt_b_ansi),
            },
        }
    }

    /// Writes the legacy flat `dialog` object for the settings file.
    ///
    /// The object has every field the dialog's own settings file uses, plus
    /// `input_backend_mode`, so an older shell and the new dialog read the same
    /// values.
    #[must_use]
    pub fn to_dialog_value(&self) -> Value {
        let mut dialog = Map::new();
        dialog.insert(
            "start_with_windows".into(),
            json!(self.general.start_with_windows),
        );
        dialog.insert(
            "show_splash_at_startup".into(),
            json!(self.general.show_splash_at_startup),
        );
        dialog.insert(
            "startup_run_mode".into(),
            json!(match self.general.startup_ui_mode {
                StartupUiMode::TopBar => 0,
                StartupUiMode::SystemTray => 1,
                StartupUiMode::LastUsed => 2,
            }),
        );
        dialog.insert(
            "auto_check_updates".into(),
            json!(self.general.auto_check_updates_weekly),
        );
        dialog.insert(
            "include_beta_updates".into(),
            json!(self.general.include_beta_updates),
        );
        dialog.insert(
            "close_button_mode".into(),
            json!(match self.general.top_bar_close_action {
                CloseAction::MinimizeToTray => 0,
                CloseAction::CloseApp => 1,
                CloseAction::AskBoth => 2,
            }),
        );
        dialog.insert(
            "input_backend_mode".into(),
            json!(self.general.input_backend_mode.dialog_index()),
        );
        dialog.insert(
            "selected_theme_idx".into(),
            json!(match self.interface.theme {
                InterfaceTheme::Default => 0,
                InterfaceTheme::Windows10 => 1,
                InterfaceTheme::Light => 2,
                InterfaceTheme::Dark => 3,
            }),
        );
        dialog.insert(
            "semi_transparent".into(),
            json!(self.interface.semi_transparent),
        );
        dialog.insert(
            "transparency_level".into(),
            json!(self.interface.transparency_level),
        );
        dialog.insert(
            "hotkey_mode_switch".into(),
            json!(self.hotkeys.toggle_keyboard_mode),
        );
        dialog.insert(
            "hotkey_output_toggle".into(),
            json!(self.hotkeys.toggle_output_mode),
        );
        dialog.insert(
            "hotkey_spell_checker".into(),
            json!(self.hotkeys.spell_checker),
        );
        dialog.insert(
            "hotkey_text_converter".into(),
            json!(self.hotkeys.text_converter),
        );
        dialog.insert(
            "hotkey_layout_switcher".into(),
            json!(self.hotkeys.switch_layout_next),
        );
        dialog.insert(
            "auto_change_input_locale".into(),
            json!(self.locale.auto_change_input_locale),
        );
        dialog.insert(
            "show_preview_window".into(),
            json!(self.phonetic.show_suggestion_window),
        );
        dialog.insert(
            "phonetic_suggestion_mode".into(),
            json!(match self.phonetic.suggestion_mode {
                SuggestionMode::Dictionary => 0,
                SuggestionMode::Character => 1,
                SuggestionMode::ClassicOnly => 2,
            }),
        );
        dialog.insert(
            "use_tab_to_browse".into(),
            json!(self.phonetic.use_tab_to_browse),
        );
        dialog.insert(
            "remember_choice".into(),
            json!(self.phonetic.remember_choice),
        );
        dialog.insert(
            "enable_auto_correct".into(),
            json!(self.phonetic.auto_correct),
        );
        dialog.insert(
            "type_jo_nukta_shift_j".into(),
            json!(self.fixed_layouts.jo_nukta_shift_j),
        );
        dialog.insert(
            "type_dot_with_pipe".into(),
            json!(self.fixed_layouts.dot_with_pipe),
        );
        dialog.insert(
            "fixed_typing_style".into(),
            json!(match self.fixed_layouts.typing_style {
                FixedTypingStyle::Modern => 0,
                FixedTypingStyle::FullOldStyle => 1,
            }),
        );
        dialog.insert(
            "enable_old_style_reph".into(),
            json!(self.fixed_layouts.old_style_reph),
        );
        dialog.insert(
            "enable_auto_vowel_forming".into(),
            json!(self.fixed_layouts.auto_vowel_forming),
        );
        dialog.insert(
            "auto_fix_chandra_position".into(),
            json!(self.fixed_layouts.fix_chandra_position),
        );
        dialog.insert(
            "enable_bangla_in_numpad".into(),
            json!(self.fixed_layouts.numpad_bangla),
        );
        dialog.insert(
            "enable_tsf_inline_composition".into(),
            json!(self.fixed_layouts.tsf_inline_composition),
        );
        dialog.insert(
            "enable_fixed_word_prediction".into(),
            json!(self.fixed_layouts.enable_word_prediction),
        );
        dialog.insert(
            "auto_commit_on_space".into(),
            json!(self.fixed_layouts.auto_commit_on_space),
        );
        dialog.insert(
            "output_as_ansi".into(),
            json!(self.output.output_mode == OutputMode::Ansi),
        );
        dialog.insert("ansi_encoding".into(), json!(self.output.ansi_encoding));
        dialog.insert(
            "mode_switch_scope_idx".into(),
            json!(match self.locale.mode_switch_scope {
                ModeSwitchScope::Global => 0,
                ModeSwitchScope::PerApplication => 1,
            }),
        );
        dialog.insert(
            "enabled_profiles".into(),
            json!({
                "phonetic": self.enabled_profiles.phonetic,
                "fixed": self.enabled_profiles.fixed,
                "ansi": self.enabled_profiles.ansi,
            }),
        );
        dialog.insert(
            "show_hotkeys_on_menu".into(),
            json!(self.interface.show_hotkeys_on_menu),
        );
        dialog.insert(
            "show_ansi_warning".into(),
            json!(self.output.warn_on_ansi_switch),
        );
        dialog.insert(
            "enable_ctrl_alt_v_unicode".into(),
            json!(self.output.ctrl_alt_v_unicode),
        );
        dialog.insert(
            "enable_ctrl_alt_b_ansi".into(),
            json!(self.output.ctrl_alt_b_ansi),
        );
        dialog.insert(
            "ignore_caps_lock".into(),
            json!(self.fixed_layouts.ignore_caps_lock),
        );
        Value::Object(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_valid_and_round_trip() {
        let config = AvroConfig::default();
        assert_eq!(config.config_version, CONFIG_VERSION);
        config.validate().expect("the defaults validate");
        let json = config.to_json().expect("serializes");
        let parsed = AvroConfig::from_json(&json).expect("parses");
        assert_eq!(parsed, config);
        assert_eq!(parsed.engine_settings(), config.engine_settings());
    }

    #[test]
    fn enabled_profiles_default_to_all_three_and_round_trip() {
        let defaults = EnabledProfilesConfig::default();
        assert!(defaults.phonetic);
        assert!(defaults.fixed);
        assert!(defaults.ansi);
        let config = AvroConfig {
            enabled_profiles: EnabledProfilesConfig {
                phonetic: true,
                fixed: false,
                ansi: true,
            },
            ..AvroConfig::default()
        };
        let json = config.to_json().expect("serializes");
        assert_eq!(AvroConfig::from_json(&json).expect("parses"), config);
    }

    #[test]
    fn a_missing_config_version_defaults_to_the_current_one() {
        let parsed: AvroConfig = serde_json::from_str("{}").expect("empty object parses");
        assert_eq!(parsed.config_version, CONFIG_VERSION);
        assert_eq!(parsed, AvroConfig::default());
    }

    #[test]
    fn serde_round_trip_preserves_non_default_values() {
        let mut config = AvroConfig {
            config_version: 7,
            ..AvroConfig::default()
        };
        config.general.input_backend_mode = InputBackendMode::ForceLowLevelHook;
        config.general.startup_ui_mode = StartupUiMode::SystemTray;
        config.interface.transparency_level = 42.5;
        config.interface.candidate_font_size = 16.0;
        config.interface.theme = InterfaceTheme::Dark;
        config.output.output_mode = OutputMode::Ansi;
        config.output.ansi_mapping = AnsiMappingProfile::Custom {
            path: r"C:\maps\v2.json".to_owned(),
        };
        config.fixed_layouts.typing_style = FixedTypingStyle::FullOldStyle;
        config.fixed_layouts.custom_layout_path = Some(r"C:\layouts\mine.json".to_owned());
        config.fixed_layouts.tsf_inline_composition = false;
        config.fixed_layouts.enable_word_prediction = false;
        config.fixed_layouts.auto_commit_on_space = false;
        config.phonetic.suggestion_mode = SuggestionMode::ClassicOnly;
        config.locale.mode_switch_scope = ModeSwitchScope::PerApplication;
        let json = config.to_json().expect("serializes");
        assert_eq!(AvroConfig::from_json(&json).expect("parses"), config);
        config.validate().expect("valid");
    }

    #[test]
    fn out_of_range_values_are_reported() {
        let mut config = AvroConfig::default();
        config.interface.transparency_level = 150.0;
        config.interface.candidate_font_size = f32::NAN;
        config.fixed_layouts.layout_id = "  ".to_owned();
        config.fixed_layouts.custom_layout_path = Some(String::new());
        config.output.ansi_mapping = AnsiMappingProfile::Custom {
            path: " ".to_owned(),
        };
        let issues = config.validate().expect_err("invalid");
        let fields: Vec<&str> = issues.issues.iter().map(|issue| issue.field).collect();
        assert!(fields.contains(&"interface.transparency_level"));
        assert!(fields.contains(&"interface.candidate_font_size"));
        assert!(fields.contains(&"fixed_layouts.layout_id"));
        assert!(fields.contains(&"fixed_layouts.custom_layout_path"));
        assert!(fields.contains(&"output.ansi_mapping.path"));
    }

    #[test]
    fn a_duplicate_hotkey_is_a_conflict() {
        let mut config = AvroConfig::default();
        config.hotkeys.switch_layout_previous = "f9".to_owned();
        let error = config.validate().expect_err("duplicate");
        assert!(
            error.issues.iter().any(|issue| {
                issue.field == "hotkeys.switch_layout_previous"
                    && issue.message.contains("F9")
                    && issue.message.contains("hotkeys.toggle_keyboard_mode")
            }),
            "{error}"
        );
    }

    #[test]
    fn a_malformed_hotkey_is_reported() {
        for bad in ["CTRL++K", "HYPER+K", "CTRL+SHIFT+"] {
            let mut config = AvroConfig::default();
            config.hotkeys.open_settings = bad.to_owned();
            let error = config.validate().expect_err(bad);
            assert!(
                error
                    .issues
                    .iter()
                    .any(|issue| issue.field == "hotkeys.open_settings"),
                "{bad}: {error}"
            );
        }
    }

    #[test]
    fn hotkeys_canonicalize_order_and_case() {
        assert_eq!(
            canonical_hotkey("shift+ctrl+a").expect("valid"),
            "CTRL+SHIFT+A"
        );
        assert_eq!(
            canonical_hotkey("control+alt+F9").expect("valid"),
            "CTRL+ALT+F9"
        );
        assert_eq!(canonical_hotkey("").expect_err("empty"), HotkeyError::Empty);
    }

    #[test]
    fn engine_settings_maps_every_section() {
        let mut config = AvroConfig::default();
        config.output.output_mode = OutputMode::Ansi;
        config.fixed_layouts.typing_style = FixedTypingStyle::FullOldStyle;
        config.fixed_layouts.layout_id = "avro-jatiyo".to_owned();
        config.fixed_layouts.layout_name = "National".to_owned();
        config.fixed_layouts.old_style_reph = false;
        config.fixed_layouts.numpad_bangla = false;
        config.phonetic.suggestion_mode = SuggestionMode::Character;
        config.phonetic.include_english = false;
        config.phonetic.auto_correct = false;
        let engine = config.engine_settings();
        assert_eq!(engine.layout_id.as_str(), "avro-jatiyo");
        assert_eq!(engine.layout_name, "National");
        assert_eq!(engine.style, TypingStyle::Old);
        assert_eq!(engine.output_mode, avro_core::OutputMode::Ansi);
        assert!(!engine.typing.old_style_reph);
        assert!(!engine.typing.numpad_bangla);
        assert_eq!(
            engine.phonetic.suggestion_mode,
            avro_core::SuggestionMode::Character
        );
        assert!(!engine.phonetic.include_english);
        assert!(!engine.phonetic.auto_correct);
    }

    #[test]
    fn the_dialog_object_has_the_current_field_count_and_round_trips() {
        let config = AvroConfig::default();
        let dialog = config.to_dialog_value();
        let object = dialog.as_object().expect("an object");
        assert_eq!(object.len(), 40, "the dialog carries one key per option");
        assert_eq!(
            object["enabled_profiles"],
            json!({"phonetic": true, "fixed": true, "ansi": true})
        );
        assert_eq!(object["input_backend_mode"], json!(0));
        assert_eq!(object["hotkey_mode_switch"], json!("F9"));
        assert_eq!(object["fixed_typing_style"], json!(0));
        let back = AvroConfig::from_dialog_value(&dialog);
        assert_eq!(back, config);
        // Every dialog field survives a changed config too.
        let mut changed = config;
        changed.general.input_backend_mode = InputBackendMode::ForceTsf;
        changed.integration.engine_preference = InputBackendMode::ForceTsf;
        changed.general.startup_ui_mode = StartupUiMode::TopBar;
        changed.general.top_bar_close_action = CloseAction::CloseApp;
        changed.interface.theme = InterfaceTheme::Light;
        changed.interface.transparency_level = 55.0;
        changed.hotkeys.toggle_keyboard_mode = "CTRL+SHIFT+B".to_owned();
        changed.locale.mode_switch_scope = ModeSwitchScope::PerApplication;
        changed.enabled_profiles.phonetic = false;
        changed.enabled_profiles.ansi = false;
        changed.phonetic.suggestion_mode = SuggestionMode::ClassicOnly;
        changed.phonetic.show_suggestion_window = false;
        changed.phonetic.auto_correct = false;
        changed.fixed_layouts.typing_style = FixedTypingStyle::FullOldStyle;
        changed.fixed_layouts.jo_nukta_shift_j = false;
        changed.fixed_layouts.tsf_inline_composition = false;
        changed.fixed_layouts.enable_word_prediction = false;
        changed.fixed_layouts.auto_commit_on_space = false;
        changed.output.output_mode = OutputMode::Ansi;
        changed.output.warn_on_ansi_switch = true;
        changed.output.ctrl_alt_b_ansi = true;
        let back = AvroConfig::from_dialog_value(&changed.to_dialog_value());
        assert_eq!(back, changed);
    }

    #[test]
    fn input_engine_preference_helpers_map_the_dialog_index_and_backends() {
        for (preference, index, hooks, tsf) in [
            (InputEnginePreference::Auto, 0, true, true),
            (InputEnginePreference::TsfOnly, 1, false, true),
            (InputEnginePreference::HookOnly, 2, true, false),
        ] {
            assert_eq!(preference.dialog_index(), index);
            assert_eq!(InputEnginePreference::from_dialog_index(index), preference);
            assert_eq!(preference.hooks_enabled(), hooks, "{preference:?}");
            assert_eq!(preference.tsf_enabled(), tsf, "{preference:?}");
        }
        // An index written by a newer shell falls back to Auto.
        for unknown in [-1, 3, 99] {
            assert_eq!(
                InputEnginePreference::from_dialog_index(unknown),
                InputEnginePreference::Auto
            );
        }
        assert_eq!(InputEnginePreference::HookOnly.dialog_index(), 2);
        assert_eq!(InputEnginePreference::Auto.dialog_index(), 0);
    }

    #[test]
    fn fixed_layout_typing_assistance_defaults_on_and_round_trips() {
        let defaults = FixedLayoutsConfig::default();
        assert!(defaults.tsf_inline_composition);
        assert!(defaults.enable_word_prediction);
        assert!(defaults.auto_commit_on_space);

        // A dialog that does not name the options keeps them on.
        let migrated = AvroConfig::from_settings_value(&json!({
            "dialog": {"fixed_typing_style": 1}
        }))
        .expect("migrates");
        assert!(migrated.fixed_layouts.tsf_inline_composition);
        assert!(migrated.fixed_layouts.enable_word_prediction);
        assert!(migrated.fixed_layouts.auto_commit_on_space);

        // The dialog writes the three keys and reads them back.
        let mut config = AvroConfig::default();
        config.fixed_layouts.tsf_inline_composition = false;
        config.fixed_layouts.enable_word_prediction = false;
        config.fixed_layouts.auto_commit_on_space = false;
        let dialog = config.to_dialog_value();
        assert_eq!(dialog["enable_tsf_inline_composition"], json!(false));
        assert_eq!(dialog["enable_fixed_word_prediction"], json!(false));
        assert_eq!(dialog["auto_commit_on_space"], json!(false));
        assert_eq!(AvroConfig::from_dialog_value(&dialog), config);

        // The typed settings round-trip them too.
        let serialized = config.to_json().expect("serializes");
        assert_eq!(AvroConfig::from_json(&serialized).expect("parses"), config);
    }

    #[test]
    fn apply_dialog_updates_the_fixed_layout_typing_assistance_options() {
        let mut config = AvroConfig::default();
        config.apply_dialog(&json!({
            "enable_tsf_inline_composition": false,
            "enable_fixed_word_prediction": false,
            "auto_commit_on_space": false
        }));
        assert!(!config.fixed_layouts.tsf_inline_composition);
        assert!(!config.fixed_layouts.enable_word_prediction);
        assert!(!config.fixed_layouts.auto_commit_on_space);
    }

    #[test]
    fn a_settings_root_with_only_a_dialog_migrates() {
        let root = json!({
            "theme": "dark",
            "dialog": {
                "input_backend_mode": 2,
                "output_as_ansi": true,
                "fixed_typing_style": 1,
                "hotkey_mode_switch": "CTRL+SPACE",
                "transparency_level": 60.0
            }
        });
        let config = AvroConfig::from_settings_value(&root).expect("migrates");
        assert_eq!(
            config.general.input_backend_mode,
            InputBackendMode::ForceLowLevelHook
        );
        assert_eq!(config.output.output_mode, OutputMode::Ansi);
        assert_eq!(
            config.fixed_layouts.typing_style,
            FixedTypingStyle::FullOldStyle
        );
        assert_eq!(config.hotkeys.toggle_keyboard_mode, "CTRL+SPACE");
        assert_eq!(config.interface.transparency_level, 60.0);
    }

    #[test]
    fn a_typed_config_object_wins_over_the_dialog_object() {
        let mut config = AvroConfig::default();
        config.general.input_backend_mode = InputBackendMode::ForceTsf;
        config.config_version = 9;
        let root = json!({
            "dialog": { "input_backend_mode": 2 },
            "config": config
        });
        let parsed = AvroConfig::from_settings_value(&root).expect("reads config");
        assert_eq!(parsed, config);
    }

    #[test]
    fn studio_presets_are_shipped_and_parse() {
        let fixed = [
            ("avro-easy-modern", "avro-easy-modern"),
            ("bijoy-layout", "bijoy-layout"),
            ("borno-fixed-modern", "borno-fixed-modern"),
            ("jatiya-modern", "jatiya-modern"),
            ("munir-optima-modern", "munir-optima-modern"),
            ("probhat-modern", "probhat-modern"),
            ("unibijoy-modern", "unibijoy-modern"),
        ];
        for (lookup, expected_id) in fixed {
            let document = shipped_layout_document(lookup).expect(lookup);
            let layout =
                avro_core::layout::load_json(document.as_bytes()).expect("studio fixed parses");
            assert_eq!(layout.id.as_str(), expected_id);
            assert_eq!(
                layout.studio_engine(),
                Some(avro_core::layout::StudioEngine::Fixed)
            );
        }
        for lookup in ["avro-phonetic-official", "avro-phonetic-kontho"] {
            let document = shipped_layout_document(lookup).expect(lookup);
            let layout =
                avro_core::layout::load_json(document.as_bytes()).expect("studio phonetic parses");
            assert_eq!(
                layout.studio_engine(),
                Some(avro_core::layout::StudioEngine::Phonetic)
            );
        }
        // Existing profiles using the legacy display name keep the legacy file.
        let legacy = shipped_layout_document("Bijoy Layout").expect("legacy");
        let layout = avro_core::layout::load_json(legacy.as_bytes()).expect("legacy parses");
        assert_eq!(layout.id.as_str(), "Bijoy Layout");
        assert!(layout.studio.is_none());
    }
}
