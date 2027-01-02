//! The 40 options the "Customize Avro Keyboard" dialog edits, in the shell's
//! settings file.
//!
//! The options live in `%APPDATA%\Avro\settings.json`, under the `dialog` key,
//! beside the Top Bar's own `topbar` key, the typed `config` object and the
//! card's `theme`. A save replaces `dialog` with the 40 current fields and
//! merges them into the typed `config` object (which also carries fields the
//! dialog does not expose, such as the fixed-layout id and fonts), bumps the
//! config version and publishes it through [`avro_ipc`] so TSF sessions and the
//! low-level hook reload without a restart.
//!
//! Old profile files stored closed choices as strings and transparency as a
//! percentage. [`load`] maps those values to the current indices and 0-255
//! range, ignores fields that no longer exist, and falls back per field when a
//! value has the wrong shape. A damaged file never stops the dialog from
//! opening.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use avro_config::{AvroConfig, EnabledProfilesConfig, InputEnginePreference};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The key every option in this module is stored under.
const KEY: &str = "dialog";
/// The top-level key for the selected Tools > Select ANSI Encoding entry.
const ANSI_ENCODING_KEY: &str = "ansi_encoding";
/// The top-level key for whether the bar was visible or in the tray.
const UI_MODE_KEY: &str = "ui_mode";

/// The number of options in [`AvroSettingsState`].
pub const FIELD_COUNT: usize = 40;

/// The top-level key holding the typed configuration object.
const CONFIG_KEY: &str = "config";

/// Every option the dialog edits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AvroSettingsState {
    /// Whether Avro Keyboard starts with Windows.
    pub start_with_windows: bool,
    /// Whether the splash screen shows at startup.
    #[serde(alias = "show_splash")]
    pub show_splash_at_startup: bool,
    /// What Avro Keyboard runs as at startup: 0 Top Bar, 1 tray, 2 last used.
    pub startup_run_mode: i32,
    /// Whether the weekly update check runs on its own.
    pub auto_check_updates: bool,
    /// Whether the update check includes beta and pre-release versions.
    #[serde(alias = "include_prerelease")]
    pub include_beta_updates: bool,
    /// What the Top Bar close button does: 0 tray, 1 exit, 2 show options.
    pub close_button_mode: i32,
    /// Input engine backend: 0 auto TSF+hook, 1 TSF only, 2 hook only.
    pub input_backend_mode: i32,

    /// Whether the Top Bar fades while it is inactive.
    pub semi_transparent: bool,
    /// The inactive Top Bar's opacity, 0 (clear) to 255 (opaque).
    pub transparency_level: f32,
    /// The chosen entry of `Default`, `Windows10`, `Light`, `Dark`.
    #[serde(alias = "theme")]
    pub selected_theme_idx: i32,

    /// Keyboard mode switching key, in canonical form (`F9`, `CTRL+SPACE`).
    pub hotkey_mode_switch: String,
    /// Unicode/ANSI toggle key, in canonical form.
    pub hotkey_output_toggle: String,
    /// Spell checker launcher key, in canonical form.
    pub hotkey_spell_checker: String,
    /// Text converter launcher key, in canonical form.
    pub hotkey_text_converter: String,
    /// Layout switcher key, in canonical form.
    pub hotkey_layout_switcher: String,

    /// Whether the input locale follows the keyboard mode.
    #[serde(alias = "locale_follows_mode")]
    pub auto_change_input_locale: bool,

    /// Whether the phonetic preview window shows.
    pub show_preview_window: bool,
    /// Suggestion mode: 0 dictionary, 1 character, 2 classic only.
    pub phonetic_suggestion_mode: i32,
    /// Whether Tab browses suggestions like the Down Arrow key.
    #[serde(alias = "tab_browses_suggestions")]
    pub use_tab_to_browse: bool,
    /// Whether the choice is remembered when several hints fit.
    #[serde(alias = "remember_hint_choice")]
    pub remember_choice: bool,
    /// Whether auto-correction is on.
    #[serde(alias = "auto_correct")]
    pub enable_auto_correct: bool,
    /// Whether Shift+J types Jo+Nukta.
    #[serde(alias = "jo_nukta_shift_j")]
    pub type_jo_nukta_shift_j: bool,
    /// Whether the pipe key types a dot.
    #[serde(alias = "dot_with_pipe_key")]
    pub type_dot_with_pipe: bool,

    /// Fixed layout typing style: 0 modern, 1 full old style.
    pub fixed_typing_style: i32,
    /// Whether the old-style Reph is enabled.
    #[serde(alias = "old_style_reph")]
    pub enable_old_style_reph: bool,
    /// Whether vowels form automatically.
    #[serde(alias = "automatic_vowel_forming")]
    pub enable_auto_vowel_forming: bool,
    /// Whether Chandra's position is corrected automatically.
    #[serde(alias = "fix_chandra")]
    pub auto_fix_chandra_position: bool,
    /// Whether the number pad types Bangla digits.
    #[serde(alias = "bangla_number_pad")]
    pub enable_bangla_in_numpad: bool,
    /// Whether TSF shows the active composition string with an underline while
    /// typing in fixed layouts.
    pub enable_tsf_inline_composition: bool,
    /// Whether fixed layouts show real-time word-prediction suggestions.
    pub enable_fixed_word_prediction: bool,
    /// Whether pressing Space commits the fixed-layout composition.
    pub auto_commit_on_space: bool,

    /// Whether output is ANSI rather than Unicode.
    pub output_as_ansi: bool,
    /// The selected ANSI encoding's menu label (a shipped `V1` … `V7` label or
    /// the label of an imported custom mapping).
    #[serde(default = "default_ansi_encoding")]
    pub ansi_encoding: String,
    /// Mode switching scope: 0 global, 1 per application window.
    #[serde(alias = "mode_switch_scope")]
    pub mode_switch_scope_idx: i32,
    /// Which Avro language-bar profiles are dynamically enabled while the app runs.
    pub enabled_profiles: EnabledProfilesConfig,
    /// Whether hotkeys are shown on the Top Bar's menus.
    pub show_hotkeys_on_menu: bool,
    /// Whether ANSI mode shows a warning.
    pub show_ansi_warning: bool,
    /// Whether Ctrl+Alt+V enables Unicode mode.
    #[serde(alias = "ctrl_alt_v_unicode")]
    pub enable_ctrl_alt_v_unicode: bool,
    /// Whether Ctrl+Alt+B enables ANSI mode.
    #[serde(alias = "ctrl_alt_b_ansi")]
    pub enable_ctrl_alt_b_ansi: bool,
    /// Whether Caps Lock is ignored while typing Bangla.
    pub ignore_caps_lock: bool,
}

/// The old name used by the Top Bar's type signature.
pub type DialogSettings = AvroSettingsState;

impl Default for AvroSettingsState {
    fn default() -> Self {
        Self {
            start_with_windows: true,
            show_splash_at_startup: true,
            startup_run_mode: 2,
            auto_check_updates: true,
            include_beta_updates: false,
            close_button_mode: 2,
            input_backend_mode: 0,
            semi_transparent: true,
            transparency_level: 80.0,
            selected_theme_idx: 0,
            hotkey_mode_switch: String::from("F9"),
            hotkey_output_toggle: String::from("F8"),
            hotkey_spell_checker: String::from("F7"),
            hotkey_text_converter: String::from("CTRL+ALT+T"),
            hotkey_layout_switcher: String::from("CTRL+ALT+L"),
            auto_change_input_locale: false,
            show_preview_window: true,
            phonetic_suggestion_mode: 0,
            use_tab_to_browse: true,
            remember_choice: true,
            enable_auto_correct: true,
            type_jo_nukta_shift_j: true,
            type_dot_with_pipe: false,
            fixed_typing_style: 0,
            enable_old_style_reph: true,
            enable_auto_vowel_forming: true,
            auto_fix_chandra_position: true,
            enable_bangla_in_numpad: true,
            enable_tsf_inline_composition: true,
            enable_fixed_word_prediction: true,
            auto_commit_on_space: true,
            output_as_ansi: false,
            ansi_encoding: default_ansi_encoding(),
            mode_switch_scope_idx: 0,
            enabled_profiles: EnabledProfilesConfig::default(),
            show_hotkeys_on_menu: false,
            show_ansi_warning: false,
            enable_ctrl_alt_v_unicode: true,
            enable_ctrl_alt_b_ansi: true,
            ignore_caps_lock: true,
        }
    }
}

impl AvroSettingsState {
    /// The input-engine preference the dialog's numeric choice selects.
    ///
    /// The index is mapped by [`InputEnginePreference::from_dialog_index`], so
    /// the dialog, the shell and the saved typed configuration agree on
    /// `0` Auto, `1` TSF only and `2` hook only.
    #[must_use]
    pub fn engine_preference(&self) -> InputEnginePreference {
        InputEnginePreference::from_dialog_index(self.input_backend_mode)
    }
}

/// The ANSI encoding selected on a fresh profile: the compiled `Default`
/// fallback (no mapping file is assumed to exist).
fn default_ansi_encoding() -> String {
    avro_config::ansi_mappings::DEFAULT_ANSI_ENCODING.to_owned()
}

/// The shell's settings file: `%APPDATA%\Avro\settings.json`.
#[must_use]
pub fn settings_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .map(|dir| dir.join("Avro").join("settings.json"))
}

/// The options stored in `path`, or the defaults.
#[must_use]
pub fn load(path: &Path) -> AvroSettingsState {
    let Ok(text) = fs::read_to_string(path) else {
        return AvroSettingsState::default();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return AvroSettingsState::default();
    };
    if let Some(dialog) = value.get(KEY).and_then(Value::as_object) {
        return state_from(Some(dialog));
    }
    if value.get(CONFIG_KEY).is_some() {
        return match AvroConfig::from_settings_value(&value) {
            Ok(config) => {
                let dialog = config.to_dialog_value();
                state_from(dialog.as_object())
            }
            Err(_) => AvroSettingsState::default(),
        };
    }
    AvroSettingsState::default()
}

/// The active keyboard layout saved in the settings file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutChoice {
    /// The layout id stored in `fixed_layouts.layout_id`.
    pub id: String,
    /// The display name stored in `fixed_layouts.layout_name`.
    pub name: String,
}

/// Reads the active layout from the settings file.
#[must_use]
pub fn load_layout(path: &Path) -> LayoutChoice {
    let root = Value::Object(read_root(path));
    let config = AvroConfig::from_settings_value(&root).unwrap_or_default();
    LayoutChoice {
        id: config.fixed_layouts.layout_id,
        name: config.fixed_layouts.layout_name,
    }
}

/// Writes the active layout into the typed config, keeping every other field.
///
/// The config version is bumped and published through [`avro_ipc`] so the hook
/// and TSF sessions hot-reload the new layout without a restart.
///
/// # Errors
///
/// [`io::Error`] when the folder or the file cannot be written.
pub fn save_layout(path: &Path, id: &str, name: &str) -> io::Result<()> {
    let mut root = read_root(path);
    let existing = Value::Object(root.clone());
    let mut config = AvroConfig::from_settings_value(&existing).unwrap_or_default();
    config.fixed_layouts.layout_id = id.to_owned();
    config.fixed_layouts.layout_name = name.to_owned();
    config.fixed_layouts.custom_layout_path = None;
    write_config(path, &mut root, &mut config)
}

/// Writes `settings` into `path`, replacing only the `dialog` object.
///
/// Keys outside `dialog` are kept. The write goes to a temporary file and is
/// renamed over the target, so a crash cannot leave half a settings file behind.
///
/// # Errors
///
/// [`io::Error`] when the folder or the file cannot be written.
pub fn save(path: &Path, settings: &AvroSettingsState) -> io::Result<()> {
    let mut root = read_root(path);
    let dialog = serde_json::to_value(settings).map_err(io::Error::other)?;
    let existing = Value::Object(root.clone());
    let mut config = AvroConfig::from_settings_value(&existing).unwrap_or_default();
    config.apply_dialog(&dialog);
    root.insert(String::from(KEY), dialog);
    write_config(path, &mut root, &mut config)
}

/// Stores `config` under the typed key after bumping and publishing the version.
fn write_config(
    path: &Path,
    root: &mut Map<String, Value>,
    config: &mut AvroConfig,
) -> io::Result<()> {
    let previous_version = root
        .get(CONFIG_KEY)
        .and_then(|config| config.get("config_version"))
        .and_then(Value::as_u64)
        .unwrap_or(avro_config::CONFIG_VERSION);
    let next_version = avro_ipc::next_version(avro_ipc::current_version().max(previous_version));
    config.config_version = next_version;
    root.insert(
        String::from(ANSI_ENCODING_KEY),
        json!(avro_config::ansi_mappings::canonical_ansi_encoding(
            &config.output.ansi_encoding
        )),
    );
    root.insert(
        String::from(CONFIG_KEY),
        serde_json::to_value(config).map_err(io::Error::other)?,
    );
    write_root(path, root)?;
    // The file is in place before the version is published: a reader that
    // observes the new version always finds the matching file.
    avro_ipc::publish(next_version);
    Ok(())
}

/// The menu label the selected ANSI encoding row shows, stored beside the
/// dialog so the typed configuration and the Tools menu agree.
#[must_use]
pub fn load_ansi_encoding_label(path: &Path) -> String {
    let root = read_root(path);
    if let Some(label) = root.get(ANSI_ENCODING_KEY).and_then(Value::as_str)
        && !label.trim().is_empty()
    {
        return avro_config::ansi_mappings::canonical_ansi_encoding(label);
    }
    // A numeric value came from the old static list, which no longer exists:
    // the compiled Default table is the safe selection.
    if root
        .get(ANSI_ENCODING_KEY)
        .and_then(Value::as_u64)
        .is_some()
    {
        return avro_config::ansi_mappings::DEFAULT_ANSI_ENCODING.to_owned();
    }
    // A profile that only carried the typed configuration.
    let config = AvroConfig::from_settings_value(&Value::Object(root.clone())).unwrap_or_default();
    avro_config::ansi_mappings::canonical_ansi_encoding(&config.output.ansi_encoding)
}

/// Reads the selected ANSI encoding from the tools menu as an index into the
/// currently discovered menu rows. An unknown or no-longer-present label falls
/// back to row 0 (the first discovered file, or `Default` when none exist).
#[must_use]
pub fn load_ansi_encoding(path: &Path) -> usize {
    let label = load_ansi_encoding_label(path);
    ansi_encoding_menu_labels()
        .iter()
        .position(|entry| entry.eq_ignore_ascii_case(&label))
        .unwrap_or(0)
}

/// Stores the selected ANSI encoding label: the top-level key the Tools menu
/// reads, and the typed configuration the hook and TSF sessions reload.
///
/// The typed `config` object is updated (and its version published) so the
/// low-level hook and the text service pick up the new table without a
/// restart, exactly like a settings Apply.
///
/// # Errors
///
/// [`io::Error`] when the folder or the file cannot be written.
pub fn save_ansi_encoding_label(path: &Path, label: &str) -> io::Result<()> {
    let mut root = read_root(path);
    let label = avro_config::ansi_mappings::canonical_ansi_encoding(label);
    root.insert(String::from(ANSI_ENCODING_KEY), json!(label));
    // The Tools menu changes the same recorded option the dialog shows.
    if let Some(dialog) = root.get_mut(KEY).and_then(Value::as_object_mut) {
        dialog.insert(String::from(ANSI_ENCODING_KEY), json!(label));
    }
    let existing = Value::Object(root.clone());
    let mut config = AvroConfig::from_settings_value(&existing).unwrap_or_default();
    config.output.ansi_encoding = label;
    write_config(path, &mut root, &mut config)
}

/// Stores the selected ANSI encoding by its row index into the currently
/// discovered menu rows. See [`save_ansi_encoding_label`].
///
/// # Errors
///
/// [`io::Error`] when the folder or the file cannot be written.
pub fn save_ansi_encoding(path: &Path, index: usize) -> io::Result<()> {
    let label = ansi_encoding_menu_labels()
        .get(index)
        .cloned()
        .unwrap_or_else(|| avro_config::ansi_mappings::DEFAULT_ANSI_ENCODING.to_owned());
    save_ansi_encoding_label(path, &label)
}

/// The Tools menu's encoding rows: the mapping files discovered in the local
/// mapping folders at runtime, or a single `Default` row when none exist. The
/// bar's `ansi-encoding` index counts into this list.
#[must_use]
pub fn ansi_encoding_menu_labels() -> Vec<String> {
    avro_config::ansi_mappings::ansi_mapping_labels(None)
}

/// Whether the bar was visible the last time it was hidden or shown.
///
/// A missing, broken or unknown value means the bar starts visible.
#[must_use]
pub fn load_last_ui_bar(path: &Path) -> bool {
    read_root(path)
        .get(UI_MODE_KEY)
        .and_then(Value::as_str)
        .is_none_or(|value| !value.eq_ignore_ascii_case("tray"))
}

/// Remembers whether the bar was left visible (`true`) or in the tray (`false`).
///
/// # Errors
///
/// [`io::Error`] when the folder or the file cannot be written.
pub fn save_last_ui_bar(path: &Path, bar_visible: bool) -> io::Result<()> {
    let mut root = read_root(path);
    root.insert(
        String::from(UI_MODE_KEY),
        json!(if bar_visible { "bar" } else { "tray" }),
    );
    write_root(path, &root)
}

/// The file's root object, or an empty one when it is missing or not an object.
fn read_root(path: &Path) -> Map<String, Value> {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

/// Writes `root` through a temporary file and a rename.
fn write_root(path: &Path, root: &Map<String, Value>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut text =
        serde_json::to_string_pretty(&Value::Object(root.clone())).map_err(io::Error::other)?;
    text.push('\n');
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, text)?;
    fs::rename(&temp, path)
}

const THEME_CHOICES: &[&str] = &["default", "windows10", "light", "dark"];
const STARTUP_CHOICES: &[&str] = &["top bar", "tray", "last used"];
const CLOSE_CHOICES: &[&str] = &["tray", "exit", "ask"];
const SUGGESTION_CHOICES: &[&str] = &["dictionary", "character", "classic only"];
const FIXED_CHOICES: &[&str] = &["modern", "old"];
const SCOPE_CHOICES: &[&str] = &["global", "per window"];
const BACKEND_CHOICES: &[&str] = &["auto", "tsf", "hook"];
/// The three choices the former index-based hotkey fields offered; used only
/// to migrate a profile that stored one of those indices.
const MODE_SWITCH_MIGRATION: [&str; 3] = ["F9", "F12", "CTRL+SPACE"];
const OUTPUT_TOGGLE_MIGRATION: [&str; 3] = ["F8", "F10", "CTRL+ALT+B"];
const SPELL_CHECKER_MIGRATION: [&str; 3] = ["F7", "F6", "CTRL+ALT+S"];
const TEXT_CONVERTER_MIGRATION: [&str; 3] = ["CTRL+ALT+T", "CTRL+SHIFT+T", "F11"];
const LAYOUT_SWITCHER_MIGRATION: [&str; 3] = ["CTRL+ALT+L", "CTRL+SHIFT+F11", "CTRL+SHIFT+L"];

/// Fields that only an older profile can contain.
const LEGACY_KEYS: &[&str] = &[
    "show_splash",
    "include_prerelease",
    "theme",
    "locale_follows_mode",
    "tab_browses_suggestions",
    "remember_hint_choice",
    "auto_correct",
    "jo_nukta_shift_j",
    "dot_with_pipe_key",
    "old_style_reph",
    "automatic_vowel_forming",
    "fix_chandra",
    "bangla_number_pad",
    "mode_switch_scope",
    "ctrl_alt_v_unicode",
    "ctrl_alt_b_ansi",
    "show_startup_wizard",
    "app_theme",
    "show_layout_switch_notification",
    "show_ansi_switch_notification",
    "hotkey_ansi_version_switch",
    "follow_caret",
    "save_candidate",
    "add_to_phonetic_dict",
    "caret_sniffer",
    "ansi_version",
    "unicode_toggle_shortcut",
    "ansi_toggle_shortcut",
    "default_layout",
    "show_layout_on_top",
    "layout_viewer_size",
    "tray_hint_show_times",
    "top_hint_show_times",
    "snap_to_top",
    "topbar_always_on_top",
];

/// Reads the `dialog` object field by field, so one wrong value costs only that
/// field. Old names and string choices are mapped before serde builds the struct.
fn state_from(dialog: Option<&Map<String, Value>>) -> AvroSettingsState {
    let Some(dialog) = dialog else {
        return AvroSettingsState::default();
    };
    let legacy = looks_legacy(dialog);
    let mut fields = Map::new();

    copy_bool(
        dialog,
        &mut fields,
        "start_with_windows",
        &["start_with_windows"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "show_splash_at_startup",
        &["show_splash_at_startup", "show_splash"],
    );
    copy_index(
        dialog,
        &mut fields,
        "startup_run_mode",
        &["startup_run_mode"],
        STARTUP_CHOICES,
    );
    copy_bool(
        dialog,
        &mut fields,
        "auto_check_updates",
        &["auto_check_updates"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "include_beta_updates",
        &["include_beta_updates", "include_prerelease"],
    );
    copy_index(
        dialog,
        &mut fields,
        "close_button_mode",
        &["close_button_mode"],
        CLOSE_CHOICES,
    );
    copy_index(
        dialog,
        &mut fields,
        "input_backend_mode",
        &["input_backend_mode"],
        BACKEND_CHOICES,
    );

    copy_bool(
        dialog,
        &mut fields,
        "semi_transparent",
        &["semi_transparent"],
    );
    copy_transparency(dialog, &mut fields, legacy);
    copy_index(
        dialog,
        &mut fields,
        "selected_theme_idx",
        &["selected_theme_idx", "theme"],
        THEME_CHOICES,
    );

    copy_hotkey(
        dialog,
        &mut fields,
        "hotkey_mode_switch",
        "hotkey_mode_switch_idx",
        &MODE_SWITCH_MIGRATION,
    );
    copy_hotkey(
        dialog,
        &mut fields,
        "hotkey_output_toggle",
        "hotkey_output_toggle_idx",
        &OUTPUT_TOGGLE_MIGRATION,
    );
    copy_hotkey(
        dialog,
        &mut fields,
        "hotkey_spell_checker",
        "hotkey_spell_checker_idx",
        &SPELL_CHECKER_MIGRATION,
    );
    copy_hotkey(
        dialog,
        &mut fields,
        "hotkey_text_converter",
        "hotkey_text_converter_idx",
        &TEXT_CONVERTER_MIGRATION,
    );
    copy_hotkey(
        dialog,
        &mut fields,
        "hotkey_layout_switcher",
        "hotkey_layout_switcher_idx",
        &LAYOUT_SWITCHER_MIGRATION,
    );

    copy_bool(
        dialog,
        &mut fields,
        "auto_change_input_locale",
        &["auto_change_input_locale", "locale_follows_mode"],
    );

    copy_bool(
        dialog,
        &mut fields,
        "show_preview_window",
        &["show_preview_window"],
    );
    copy_index(
        dialog,
        &mut fields,
        "phonetic_suggestion_mode",
        &["phonetic_suggestion_mode"],
        SUGGESTION_CHOICES,
    );
    copy_bool(
        dialog,
        &mut fields,
        "use_tab_to_browse",
        &["use_tab_to_browse", "tab_browses_suggestions"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "remember_choice",
        &["remember_choice", "remember_hint_choice"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "enable_auto_correct",
        &["enable_auto_correct", "auto_correct"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "type_jo_nukta_shift_j",
        &["type_jo_nukta_shift_j", "jo_nukta_shift_j"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "type_dot_with_pipe",
        &["type_dot_with_pipe", "dot_with_pipe_key"],
    );

    copy_index(
        dialog,
        &mut fields,
        "fixed_typing_style",
        &["fixed_typing_style"],
        FIXED_CHOICES,
    );
    copy_bool(
        dialog,
        &mut fields,
        "enable_old_style_reph",
        &["enable_old_style_reph", "old_style_reph"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "enable_auto_vowel_forming",
        &["enable_auto_vowel_forming", "automatic_vowel_forming"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "auto_fix_chandra_position",
        &["auto_fix_chandra_position", "fix_chandra"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "enable_bangla_in_numpad",
        &["enable_bangla_in_numpad", "bangla_number_pad"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "enable_tsf_inline_composition",
        &["enable_tsf_inline_composition"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "enable_fixed_word_prediction",
        &["enable_fixed_word_prediction"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "auto_commit_on_space",
        &["auto_commit_on_space"],
    );

    copy_bool(dialog, &mut fields, "output_as_ansi", &["output_as_ansi"]);
    // The selected ANSI encoding travels with the dialog (the Tools menu and
    // the Global Output page edit the same record), so a save from either
    // place keeps the other's choice (R-D61).
    let ansi_encoding = ansi_encoding_from_dialog(dialog);
    fields.insert(String::from("ansi_encoding"), json!(ansi_encoding));
    copy_index(
        dialog,
        &mut fields,
        "mode_switch_scope_idx",
        &["mode_switch_scope_idx", "mode_switch_scope"],
        SCOPE_CHOICES,
    );
    copy_enabled_profiles(dialog, &mut fields);
    copy_bool(
        dialog,
        &mut fields,
        "show_hotkeys_on_menu",
        &["show_hotkeys_on_menu"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "show_ansi_warning",
        &["show_ansi_warning"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "enable_ctrl_alt_v_unicode",
        &["enable_ctrl_alt_v_unicode", "ctrl_alt_v_unicode"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "enable_ctrl_alt_b_ansi",
        &["enable_ctrl_alt_b_ansi", "ctrl_alt_b_ansi"],
    );
    copy_bool(
        dialog,
        &mut fields,
        "ignore_caps_lock",
        &["ignore_caps_lock"],
    );

    let mut state: AvroSettingsState =
        serde_json::from_value(Value::Object(fields)).unwrap_or_default();
    state.startup_run_mode = clamp_choice(state.startup_run_mode, 3);
    state.close_button_mode = clamp_choice(state.close_button_mode, 3);
    state.input_backend_mode = clamp_choice(state.input_backend_mode, 3);
    state.selected_theme_idx = clamp_choice(state.selected_theme_idx, 4);
    state.phonetic_suggestion_mode = clamp_choice(state.phonetic_suggestion_mode, 3);
    state.fixed_typing_style = clamp_choice(state.fixed_typing_style, 2);
    state.mode_switch_scope_idx = clamp_choice(state.mode_switch_scope_idx, 2);
    state.transparency_level = state.transparency_level.clamp(0.0, 255.0);
    state
}

/// The ANSI encoding a dialog object names.
///
/// The current format stores the menu label; a numeric value from the old
/// static list no longer maps to a name and becomes the compiled `Default`
/// fallback.
fn ansi_encoding_from_dialog(dialog: &Map<String, Value>) -> String {
    if let Some(label) = dialog
        .get("ansi_encoding")
        .and_then(Value::as_str)
        .filter(|label| !label.trim().is_empty())
    {
        return avro_config::ansi_mappings::canonical_ansi_encoding(label);
    }
    avro_config::ansi_mappings::DEFAULT_ANSI_ENCODING.to_owned()
}

/// Reads one hotkey setting field. The current format is a string in canonical
/// form; the previous profile stored an index into three built-in choices under
/// `<name>_idx`, and an older one stored a string under `<name>`.
fn copy_hotkey(
    dialog: &Map<String, Value>,
    out: &mut Map<String, Value>,
    name: &str,
    legacy_idx: &str,
    migration: &[&str; 3],
) {
    if let Some(value) = dialog.get(name) {
        let canonical = match value {
            Value::String(text) => crate::hotkey::normalize_setting(text),
            Value::Number(_) => migrated_hotkey(value, migration),
            _ => None,
        };
        if let Some(canonical) = canonical {
            out.insert(String::from(name), json!(canonical));
        }
        return;
    }
    if let Some(value) = dialog.get(legacy_idx)
        && let Some(canonical) = migrated_hotkey(value, migration)
    {
        out.insert(String::from(name), json!(canonical));
    }
}

/// Maps an old numeric hotkey index to one of the three built-in choices.
fn migrated_hotkey(value: &Value, migration: &[&str; 3]) -> Option<String> {
    let index = value
        .as_u64()
        .and_then(|index| usize::try_from(index).ok())?;
    crate::hotkey::normalize_setting(migration.get(index)?)
}

fn looks_legacy(dialog: &Map<String, Value>) -> bool {
    LEGACY_KEYS.iter().any(|key| dialog.contains_key(*key))
}

fn first<'a>(dialog: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|key| dialog.get(*key))
}

fn copy_bool(dialog: &Map<String, Value>, out: &mut Map<String, Value>, name: &str, keys: &[&str]) {
    if let Some(value) = first(dialog, keys).and_then(Value::as_bool) {
        out.insert(String::from(name), Value::Bool(value));
    }
}

fn copy_enabled_profiles(dialog: &Map<String, Value>, out: &mut Map<String, Value>) {
    let Some(nested) = dialog.get("enabled_profiles").and_then(Value::as_object) else {
        return;
    };
    let mut profiles = Map::new();
    for key in ["phonetic", "fixed", "ansi"] {
        if let Some(value) = nested.get(key).and_then(Value::as_bool) {
            profiles.insert(String::from(key), Value::Bool(value));
        }
    }
    if !profiles.is_empty() {
        out.insert(String::from("enabled_profiles"), Value::Object(profiles));
    }
}

fn copy_index(
    dialog: &Map<String, Value>,
    out: &mut Map<String, Value>,
    name: &str,
    keys: &[&str],
    choices: &[&str],
) {
    let Some(value) = first(dialog, keys) else {
        return;
    };
    let index = match value {
        Value::Number(number) => number
            .as_i64()
            .and_then(|number| i32::try_from(number).ok()),
        Value::String(text) => choice_index(text, choices),
        _ => None,
    };
    if let Some(index) = index {
        out.insert(String::from(name), json!(index));
    }
}

fn copy_transparency(dialog: &Map<String, Value>, out: &mut Map<String, Value>, legacy: bool) {
    let Some(value) = dialog.get("transparency_level").and_then(Value::as_f64) else {
        return;
    };
    if !value.is_finite() {
        return;
    }
    let level = if legacy {
        (value.clamp(0.0, 100.0) * 255.0 / 100.0).round()
    } else {
        value.clamp(0.0, 255.0)
    };
    out.insert(String::from("transparency_level"), json!(level));
}

fn choice_index(text: &str, choices: &[&str]) -> Option<i32> {
    let mut wanted = canonical(text);
    if choices == SCOPE_CHOICES && wanted == "per application" {
        wanted = String::from("per window");
    }
    choices
        .iter()
        .position(|choice| canonical(choice) == wanted)
        .and_then(|index| i32::try_from(index).ok())
}

fn canonical(text: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for character in text.trim().chars() {
        if character == '-' || character == '_' || character.is_whitespace() {
            gap = !out.is_empty();
        } else {
            if gap {
                out.push(' ');
                gap = false;
            }
            out.extend(character.to_lowercase());
        }
    }
    out
}

fn clamp_choice(value: i32, count: i32) -> i32 {
    value.clamp(0, count - 1)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("avro-dialog-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// A state where every field differs from its default.
    pub(crate) fn everything_changed() -> AvroSettingsState {
        AvroSettingsState {
            start_with_windows: false,
            show_splash_at_startup: false,
            startup_run_mode: 1,
            auto_check_updates: false,
            include_beta_updates: true,
            close_button_mode: 1,
            input_backend_mode: 2,
            semi_transparent: false,
            transparency_level: 180.0,
            selected_theme_idx: 3,
            hotkey_mode_switch: String::from("CTRL+SHIFT+M"),
            hotkey_output_toggle: String::from("CTRL+ALT+O"),
            hotkey_spell_checker: String::from("F5"),
            hotkey_text_converter: String::from("CTRL+ALT+C"),
            hotkey_layout_switcher: String::from("CTRL+ALT+K"),
            auto_change_input_locale: true,
            show_preview_window: false,
            phonetic_suggestion_mode: 2,
            use_tab_to_browse: false,
            remember_choice: false,
            enable_auto_correct: false,
            type_jo_nukta_shift_j: false,
            type_dot_with_pipe: true,
            fixed_typing_style: 1,
            enable_old_style_reph: false,
            enable_auto_vowel_forming: false,
            auto_fix_chandra_position: false,
            enable_bangla_in_numpad: false,
            enable_tsf_inline_composition: false,
            enable_fixed_word_prediction: false,
            auto_commit_on_space: false,
            output_as_ansi: true,
            ansi_encoding: String::from("V6 (BanglaPedia-Lekhoni)"),
            mode_switch_scope_idx: 1,
            enabled_profiles: EnabledProfilesConfig {
                phonetic: false,
                fixed: false,
                ansi: false,
            },
            show_hotkeys_on_menu: true,
            show_ansi_warning: true,
            enable_ctrl_alt_v_unicode: false,
            enable_ctrl_alt_b_ansi: true,
            ignore_caps_lock: false,
        }
    }

    #[test]
    fn every_option_survives_a_save_and_a_load() {
        let dir = folder("round-trip");
        let path = dir.join("settings.json");
        assert_eq!(
            load(&path),
            AvroSettingsState::default(),
            "no file, no options"
        );

        save(&path, &everything_changed()).expect("written");
        assert_eq!(load(&path), everything_changed());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_the_dialog_writes_typed_config_and_version_and_keeps_typed_fields() {
        let dir = folder("typed");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(
            &path,
            r#"{"config": {
                "config_version": 4,
                "fixed_layouts": {"layout_id": "Bijoy Layout", "layout_name": "Bijoy Layout"},
                "interface": {"candidate_font_family": "Noto Sans Bengali", "top_bar_visible": false},
                "hotkeys": {"show_hide_top_bar": "CTRL+ALT+H"}
            }}"#,
        )
        .unwrap();
        save(&path, &everything_changed()).expect("written");

        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let config = &value[CONFIG_KEY];
        assert!(config["config_version"].as_u64().unwrap() > 4);
        assert_eq!(config["general"]["input_backend_mode"], "hook_only");
        assert_eq!(config["general"]["start_with_windows"], false);
        assert_eq!(config["fixed_layouts"]["layout_id"], "Bijoy Layout");
        assert_eq!(config["fixed_layouts"]["tsf_inline_composition"], false);
        assert_eq!(config["fixed_layouts"]["enable_word_prediction"], false);
        assert_eq!(config["fixed_layouts"]["auto_commit_on_space"], false);
        assert_eq!(
            config["interface"]["candidate_font_family"],
            "Noto Sans Bengali"
        );
        assert_eq!(config["interface"]["top_bar_visible"], false);
        assert_eq!(config["hotkeys"]["show_hide_top_bar"], "CTRL+ALT+H");
        assert_eq!(value[KEY]["input_backend_mode"], 2);
        assert_eq!(
            config["enabled_profiles"],
            json!({"phonetic": false, "fixed": false, "ansi": false})
        );
        assert_eq!(config["locale"]["auto_change_input_locale"], true);
        assert_eq!(load(&path).input_backend_mode, 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_typed_config_without_a_dialog_object_loads_into_the_dialog() {
        let dir = folder("typed-only");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(
            &path,
            r#"{"config": {
                "general": {"input_backend_mode": "force_tsf"},
                "locale": {"mode_switch_scope": "per_application"},
                "enabled_profiles": {"fixed": false},
                "phonetic": {"suggestion_mode": "classic_only"},
                "fixed_layouts": {
                    "tsf_inline_composition": false,
                    "enable_word_prediction": false,
                    "auto_commit_on_space": false
                }
            }}"#,
        )
        .unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.input_backend_mode, 1);
        assert_eq!(loaded.mode_switch_scope_idx, 1);
        assert!(loaded.enabled_profiles.phonetic);
        assert!(!loaded.enabled_profiles.fixed);
        assert!(loaded.enabled_profiles.ansi);
        assert_eq!(loaded.phonetic_suggestion_mode, 2);
        assert!(!loaded.enable_tsf_inline_composition);
        assert!(!loaded.enable_fixed_word_prediction);
        assert!(!loaded.auto_commit_on_space);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_dialog_has_exactly_the_current_fields() {
        let dir = folder("keys");
        let path = dir.join("settings.json");
        save(&path, &everything_changed()).expect("written");
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let dialog = value[KEY].as_object().expect("a dialog object");
        assert_eq!(dialog.len(), FIELD_COUNT);
        for removed in [
            "show_startup_wizard",
            "app_theme",
            "snap_to_top",
            "topbar_always_on_top",
            "ansi_version",
            "default_layout",
            "follow_caret",
            "theme",
            "bangla_locale",
        ] {
            assert!(!dialog.contains_key(removed), "{removed} must not be saved");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_defaults_are_the_documented_ones() {
        let defaults = AvroSettingsState::default();
        assert!(defaults.start_with_windows);
        assert!(defaults.show_splash_at_startup);
        assert_eq!(defaults.startup_run_mode, 2);
        assert!(defaults.auto_check_updates);
        assert!(!defaults.include_beta_updates);
        assert_eq!(defaults.close_button_mode, 2);
        assert_eq!(defaults.input_backend_mode, 0);
        assert!(defaults.semi_transparent);
        assert_eq!(defaults.transparency_level, 80.0);
        assert_eq!(defaults.selected_theme_idx, 0);
        assert_eq!(defaults.hotkey_mode_switch, "F9");
        assert_eq!(defaults.hotkey_output_toggle, "F8");
        assert_eq!(defaults.hotkey_spell_checker, "F7");
        assert_eq!(defaults.hotkey_text_converter, "CTRL+ALT+T");
        assert_eq!(defaults.hotkey_layout_switcher, "CTRL+ALT+L");
        assert!(!defaults.auto_change_input_locale);
        assert!(defaults.show_preview_window);
        assert_eq!(defaults.phonetic_suggestion_mode, 0);
        assert!(defaults.use_tab_to_browse);
        assert!(defaults.remember_choice);
        assert!(defaults.enable_auto_correct);
        assert!(defaults.type_jo_nukta_shift_j);
        assert!(!defaults.type_dot_with_pipe);
        assert_eq!(defaults.fixed_typing_style, 0);
        assert!(defaults.enable_old_style_reph);
        assert!(defaults.enable_auto_vowel_forming);
        assert!(defaults.auto_fix_chandra_position);
        assert!(defaults.enable_bangla_in_numpad);
        assert!(defaults.enable_tsf_inline_composition);
        assert!(defaults.enable_fixed_word_prediction);
        assert!(defaults.auto_commit_on_space);
        assert!(!defaults.output_as_ansi);
        assert_eq!(defaults.mode_switch_scope_idx, 0);
        assert!(defaults.enabled_profiles.phonetic);
        assert!(defaults.enabled_profiles.fixed);
        assert!(defaults.enabled_profiles.ansi);
        assert!(!defaults.show_hotkeys_on_menu);
        assert!(!defaults.show_ansi_warning);
        assert!(defaults.enable_ctrl_alt_v_unicode);
        assert!(defaults.enable_ctrl_alt_b_ansi);
        assert!(defaults.ignore_caps_lock);
    }

    #[test]
    fn the_dialog_index_selects_the_input_engine_preference() {
        let cases = [
            (0, InputEnginePreference::Auto),
            (1, InputEnginePreference::TsfOnly),
            (2, InputEnginePreference::HookOnly),
            // An out-of-range value falls back to Auto instead of picking a backend.
            (99, InputEnginePreference::Auto),
        ];
        for (index, expected) in cases {
            let state = AvroSettingsState {
                input_backend_mode: index,
                ..AvroSettingsState::default()
            };
            assert_eq!(state.engine_preference(), expected, "index {index}");
        }
    }

    #[test]
    fn saving_the_dialog_keeps_the_bar_and_theme_and_drops_old_dialog_keys() {
        let dir = folder("merge");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(
            &path,
            r#"{"theme": "dark", "topbar": {"x": 1180, "y": 0},
                "dialog": {"future_option": 1, "show_startup_wizard": false}}"#,
        )
        .unwrap();

        save(&path, &AvroSettingsState::default()).expect("written");

        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["theme"], "dark");
        assert_eq!(value["topbar"]["x"], 1180);
        let dialog = value[KEY].as_object().unwrap();
        assert_eq!(dialog.len(), FIELD_COUNT);
        assert!(!dialog.contains_key("future_option"));
        assert!(!dialog.contains_key("show_startup_wizard"));
        assert_eq!(dialog["show_splash_at_startup"], true);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_legacy_file_maps_old_names_choices_and_transparency() {
        let dir = folder("legacy");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(
            &path,
            r#"{"dialog": {
                "show_splash": false, "include_prerelease": true,
                "startup_run_mode": "top-bar", "close_button_mode": "exit",
                "theme": "light",
                "hotkey_mode_switch": "F12", "hotkey_output_toggle": "Ctrl + Alt + B",
                "hotkey_spell_checker": "F6", "hotkey_text_converter": "F11",
                "hotkey_layout_switcher": "Ctrl + Shift + F11", "transparency_level": 80,
                "locale_follows_mode": true,
                "phonetic_suggestion_mode": "classic-only",
                "tab_browses_suggestions": false, "remember_hint_choice": false,
                "auto_correct": false, "jo_nukta_shift_j": false, "dot_with_pipe_key": true,
                "fixed_typing_style": "old", "old_style_reph": false,
                "automatic_vowel_forming": false, "fix_chandra": false,
                "bangla_number_pad": false, "mode_switch_scope": "per-window",
                "ctrl_alt_v_unicode": false, "ctrl_alt_b_ansi": true,
                "show_startup_wizard": false, "app_theme": "dark", "ansi_version": "v7"
            }}"#,
        )
        .unwrap();

        let loaded = load(&path);
        assert!(!loaded.show_splash_at_startup);
        assert!(loaded.include_beta_updates);
        assert_eq!(loaded.startup_run_mode, 0);
        assert_eq!(loaded.close_button_mode, 1);
        assert_eq!(loaded.selected_theme_idx, 2);
        assert_eq!(loaded.hotkey_mode_switch, "F12");
        assert_eq!(loaded.hotkey_output_toggle, "CTRL+ALT+B");
        assert_eq!(loaded.hotkey_spell_checker, "F6");
        assert_eq!(loaded.hotkey_text_converter, "F11");
        assert_eq!(loaded.hotkey_layout_switcher, "CTRL+SHIFT+F11");
        assert_eq!(loaded.transparency_level, 204.0);
        assert!(loaded.auto_change_input_locale);
        assert_eq!(loaded.phonetic_suggestion_mode, 2);
        assert!(!loaded.use_tab_to_browse);
        assert!(!loaded.remember_choice);
        assert!(!loaded.enable_auto_correct);
        assert!(!loaded.type_jo_nukta_shift_j);
        assert!(loaded.type_dot_with_pipe);
        assert_eq!(loaded.fixed_typing_style, 1);
        assert!(!loaded.enable_old_style_reph);
        assert!(!loaded.enable_auto_vowel_forming);
        assert!(!loaded.auto_fix_chandra_position);
        assert!(!loaded.enable_bangla_in_numpad);
        assert_eq!(loaded.mode_switch_scope_idx, 1);
        assert!(!loaded.enable_ctrl_alt_v_unicode);
        assert!(loaded.enable_ctrl_alt_b_ansi);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn numeric_hotkey_indices_migrate_to_named_keys() {
        let dir = folder("hotkey-index");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(
            &path,
            r#"{"dialog": {
                "hotkey_mode_switch_idx": 1, "hotkey_output_toggle_idx": 1,
                "hotkey_spell_checker_idx": 1, "hotkey_text_converter_idx": 1,
                "hotkey_layout_switcher_idx": 1
            }}"#,
        )
        .unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.hotkey_mode_switch, "F12");
        assert_eq!(loaded.hotkey_output_toggle, "F10");
        assert_eq!(loaded.hotkey_spell_checker, "F6");
        assert_eq!(loaded.hotkey_text_converter, "CTRL+SHIFT+T");
        assert_eq!(loaded.hotkey_layout_switcher, "CTRL+SHIFT+F11");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_a_layout_updates_only_the_layout_and_publishes_a_new_version() {
        let dir = folder("layout-save");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        assert_eq!(
            load_layout(&path),
            LayoutChoice {
                id: "avrophonetic*".to_owned(),
                name: "Avro Phonetic".to_owned(),
            }
        );
        fs::write(
            &path,
            r#"{"config": {
                "config_version": 4,
                "fixed_layouts": {
                    "layout_id": "old",
                    "layout_name": "Old",
                    "custom_layout_path": "C:\\custom.json",
                    "style": "old"
                },
                "interface": {"candidate_font_family": "Noto Sans Bengali"},
                "hotkeys": {"show_hide_top_bar": "CTRL+ALT+H"}
            }, "dialog": {"output_as_ansi": true}}"#,
        )
        .unwrap();
        save_layout(&path, "bijoy-layout", "Bijoy Layout").expect("written");
        let value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let config = &value[CONFIG_KEY];
        assert!(config["config_version"].as_u64().unwrap() > 4);
        assert_eq!(config["fixed_layouts"]["layout_id"], "bijoy-layout");
        assert_eq!(config["fixed_layouts"]["layout_name"], "Bijoy Layout");
        assert!(config["fixed_layouts"]["custom_layout_path"].is_null());
        assert_eq!(config["fixed_layouts"]["style"], "old");
        assert_eq!(
            config["interface"]["candidate_font_family"],
            "Noto Sans Bengali"
        );
        assert_eq!(value["dialog"]["output_as_ansi"], true);
        assert_eq!(
            load_layout(&path),
            LayoutChoice {
                id: "bijoy-layout".to_owned(),
                name: "Bijoy Layout".to_owned(),
            }
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_hotkey_strings_load_and_invalid_ones_keep_the_default() {
        let dir = folder("hotkey-custom");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(
            &path,
            r#"{"dialog": {
                "hotkey_mode_switch": "ctrl + shift + m",
                "hotkey_output_toggle": "ALT+SHIFT",
                "hotkey_spell_checker": "None"
            }}"#,
        )
        .unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.hotkey_mode_switch, "CTRL+SHIFT+M");
        assert_eq!(loaded.hotkey_output_toggle, "F8", "invalid falls back");
        assert_eq!(loaded.hotkey_spell_checker, "", "None clears the key");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_partial_file_keeps_the_defaults_for_what_it_does_not_name() {
        let dir = folder("partial");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"dialog": {"theme": "light"}}"#).unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.selected_theme_idx, 2);
        assert!(loaded.start_with_windows);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_file_or_field_falls_back_to_defaults() {
        let dir = folder("broken");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        for text in [
            "not json",
            "[]",
            r#"{"dialog": "left"}"#,
            r#"{"dialog": {"show_splash_at_startup": "yes"}}"#,
            r#"{"dialog": {"selected_theme_idx": {"bad": 1}}}"#,
            r#"{"dialog": {"startup_run_mode": "from-the-future"}}"#,
        ] {
            fs::write(&path, text).unwrap();
            assert_eq!(load(&path), AvroSettingsState::default(), "{text}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn numbers_outside_their_domains_are_clamped() {
        let dir = folder("clamp");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");

        fs::write(&path, r#"{"dialog": {"transparency_level": 900}}"#).unwrap();
        assert_eq!(load(&path).transparency_level, 255.0);
        fs::write(&path, r#"{"dialog": {"transparency_level": -3}}"#).unwrap();
        assert_eq!(load(&path).transparency_level, 0.0);
        fs::write(
            &path,
            r#"{"dialog": {"startup_run_mode": 99, "selected_theme_idx": 7}}"#,
        )
        .unwrap();
        let loaded = load(&path);
        assert_eq!(loaded.startup_run_mode, 2);
        assert_eq!(loaded.selected_theme_idx, 3);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_ansi_encoding_choice_is_kept_beside_the_dialog() {
        let dir = folder("ansi-encoding");
        let path = dir.join("settings.json");
        save(&path, &everything_changed()).expect("written");
        assert_eq!(load(&path), everything_changed());

        // The menu rows are discovered from the mapping folders; selecting a
        // row stores that row's label and reads back as the same row.
        let labels = ansi_encoding_menu_labels();
        assert!(!labels.is_empty(), "the menu always has at least Default");
        let chosen = labels.len() - 1;
        save_ansi_encoding(&path, chosen).expect("written");
        assert_eq!(load_ansi_encoding(&path), chosen);
        assert_eq!(load_ansi_encoding_label(&path), labels[chosen]);
        let mut expected = everything_changed();
        expected.ansi_encoding = labels[chosen].clone();
        assert_eq!(load(&path), expected);

        // A selection from either place keeps the Tools menu label, the
        // dialog record and the typed config on the same encoding.
        let root: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(root["ansi_encoding"], json!(labels[chosen]));
        assert_eq!(root["dialog"]["ansi_encoding"], json!(labels[chosen]));
        assert_eq!(
            root["config"]["output"]["ansi_encoding"],
            json!(labels[chosen])
        );

        // An old numeric value selects the compiled Default fallback.
        fs::write(&path, r#"{"ansi_encoding": 99}"#).unwrap();
        assert_eq!(load_ansi_encoding_label(&path), "Default");
        assert_eq!(load_ansi_encoding(&path), 0);
        fs::write(&path, r#"{"ansi_encoding": "Default"}"#).unwrap();
        assert_eq!(load_ansi_encoding(&path), 0);
        assert_eq!(load_ansi_encoding(&dir.join("missing.json")), 0);
        assert_eq!(
            load_ansi_encoding_label(&dir.join("missing.json")),
            "Default"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_last_ui_mode_survives_and_keeps_the_dialog() {
        let dir = folder("ui-mode");
        let path = dir.join("settings.json");
        save(&path, &everything_changed()).expect("written");
        assert!(load_last_ui_bar(&path), "missing means visible");
        save_last_ui_bar(&path, false).expect("written");
        assert!(!load_last_ui_bar(&path));
        assert_eq!(load(&path), everything_changed(), "the dialog is untouched");
        save_last_ui_bar(&path, true).expect("written");
        assert!(load_last_ui_bar(&path));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_folder_is_created() {
        let dir = folder("create");
        let path = dir.join("nested").join("settings.json");
        save(&path, &everything_changed()).expect("the folder is made");
        assert_eq!(load(&path), everything_changed());
        let _ = fs::remove_dir_all(&dir);
    }
}
