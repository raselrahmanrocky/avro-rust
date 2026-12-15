//! Every option the "Customize Avro Keyboard" dialog edits, in the shell's
//! settings file (R-D48, R-D49).
//!
//! The options live in `%APPDATA%\Avro\settings.json`, under the `dialog` key,
//! beside the Top Bar's own `topbar` key (R-D46) and the card's `theme` (R-D41):
//!
//! ```json
//! {"theme": "dark",
//!  "topbar": {"x": 1180, "y": 0},
//!  "dialog": {"start_with_windows": true, "startup_run_mode": "last-used"}}
//! ```
//!
//! **Only that key is written, and inside it every field this version owns.**
//! A save reads the file, merges, and renames a temporary file over the target,
//! so:
//!
//! * saving the dialog cannot delete the bar's position or the card's theme;
//! * a field a later version adds beside these is kept, even though this build
//!   does not know what it means;
//! * a crash cannot leave half a settings file behind.
//!
//! A missing file, a file that is not JSON, a `dialog` value that is not an
//! object, and a field of the wrong shape each cost only that field, so a
//! damaged settings file never stops the dialog from opening — it costs the
//! remembered options, never the dialog.
//!
//! Nothing here mentions Slint. That is deliberate: the file is the shell's, and
//! [`crate::settings`] is the small bridge that copies these values into the
//! window's `Settings` global. Keeping the two apart is what lets this module —
//! the part with the rules — be tested with no display at all.
//!
//! The path is a parameter, not a constant, so a test never reads or writes the
//! real profile; [`settings_path`] is what the window uses.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

/// The key every option in this module is stored under.
const KEY: &str = "dialog";

/// Declares one closed set of options: its variants, the id each one is stored
/// as, and the conversion to and from the index the dialog's radio buttons use.
///
/// The order of the variants **is** the order of the controls in
/// `ui/settings.slint`: [`Self::ALL`] is what an index means, so the two lists
/// have to agree, and a test asserts that every id round-trips.
macro_rules! choices {
    ($(#[$doc:meta])* $name:ident { $($variant:ident => $id:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name {
            $(
                #[doc = concat!("The option stored as `", $id, "`.")]
                $variant,
            )+
        }

        impl $name {
            /// Every variant, in the order the dialog shows them.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The id this option is stored under.
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $id),+
                }
            }

            /// The option an id names, or `None` when it names nothing this
            /// build knows — a file edited by hand, or by a later version.
            #[must_use]
            pub fn parse(text: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|option| option.as_str() == text)
            }

            /// The radio button's index for this option.
            #[must_use]
            pub fn index(self) -> i32 {
                i32::try_from(
                    Self::ALL
                        .iter()
                        .position(|option| *option == self)
                        .unwrap_or_default(),
                )
                .unwrap_or_default()
            }

            /// The option a radio button's index names, or `None` when the
            /// index is past the end of the list.
            #[must_use]
            pub fn from_index(index: i32) -> Option<Self> {
                usize::try_from(index)
                    .ok()
                    .and_then(|index| Self::ALL.get(index))
                    .copied()
            }
        }
    };
}

choices! {
    /// What the dialog runs as when Windows starts.
    StartupRunMode {
        TopBar => "top-bar",
        Tray => "tray",
        LastUsed => "last-used",
    }
}

choices! {
    /// What the Top Bar's close button does.
    CloseButtonMode {
        Tray => "tray",
        Exit => "exit",
        Ask => "ask",
    }
}

choices! {
    /// The Top Bar's colour theme.
    ThemeChoice {
        Default => "default",
        Windows10 => "windows10",
        Light => "light",
        Dark => "dark",
    }
}

choices! {
    /// Which Bangla the layouts type.
    BanglaLocale {
        India => "india",
        Bangladesh => "bangladesh",
        Assamese => "assamese",
    }
}

choices! {
    /// Where Avro Phonetic's suggestions come from by default.
    SuggestionMode {
        Dictionary => "dictionary",
        Character => "character",
        ClassicOnly => "classic-only",
    }
}

choices! {
    /// How the fixed keyboard layouts type.
    FixedTypingStyle {
        Modern => "modern",
        Old => "old",
    }
}

choices! {
    /// Which windows a keyboard mode change applies to.
    ModeSwitchScope {
        Global => "global",
        PerWindow => "per-window",
    }
}

choices! {
    /// Whether the dialog and the rest of the shell follow Windows' own light
    /// and dark mode, or force one of them.
    ///
    /// The registry key is `AppThemeMode`, whose live value is `WINDOWS`.
    AppTheme {
        Windows => "windows",
        Light => "light",
        Dark => "dark",
    }
}

/// Every option the dialog edits, with the defaults a fresh profile gets.
///
/// The defaults are the `.slint` file's own defaults: opening the dialog on a
/// machine with no settings file must show exactly what
/// [`DialogSettings::default`] says, or the first `Apply` would silently change
/// options the user never touched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogSettings {
    /// Whether Avro Keyboard starts with Windows.
    pub start_with_windows: bool,
    /// Whether the splash screen shows at startup.
    pub show_splash: bool,
    /// What Avro Keyboard runs as when Windows starts.
    pub startup_run_mode: StartupRunMode,
    /// Whether the weekly update check runs on its own.
    pub auto_check_updates: bool,
    /// Whether that check also offers beta and pre-release versions.
    pub include_prerelease: bool,
    /// What the Top Bar's close button does.
    pub close_button_mode: CloseButtonMode,
    /// Whether the Top Bar fades while it is inactive.
    pub semi_transparent: bool,
    /// The inactive Top Bar's opacity, `0` (clear) to `255` (opaque).
    pub transparency_level: u8,
    /// The chosen skin's id, or `"none"` for the built-in bar.
    ///
    /// It is an id and not a display name, for the reason R-D47 gives: two
    /// skins can call themselves the same thing, so a name would name two
    /// files. Resolving it to a skin is the shell's job.
    pub skin: String,
    /// The Top Bar's colour theme.
    pub theme: ThemeChoice,
    /// The key that switches keyboard mode.
    pub hotkey_mode_switch: String,
    /// The key that switches between Unicode and ANSI output.
    pub hotkey_output_toggle: String,
    /// The key that opens the Bangla spell checker.
    pub hotkey_spell_checker: String,
    /// The key that opens the text converter.
    pub hotkey_text_converter: String,
    /// The key that opens the layout switcher.
    pub hotkey_layout_switcher: String,
    /// Whether the input locale follows the keyboard mode.
    pub locale_follows_mode: bool,
    /// Which Bangla the layouts type.
    pub bangla_locale: BanglaLocale,
    /// Whether the phonetic preview window shows.
    pub show_preview_window: bool,
    /// Where suggestions come from by default.
    pub phonetic_suggestion_mode: SuggestionMode,
    /// Whether Tab browses the suggestions like the Down Arrow key.
    pub tab_browses_suggestions: bool,
    /// Whether the choice is remembered when several hints fit.
    pub remember_hint_choice: bool,
    /// Whether auto-correction is on.
    pub auto_correct: bool,
    /// Whether Shift+J types Jo+Nukta.
    pub jo_nukta_shift_j: bool,
    /// Whether the pipe key types a dot.
    pub dot_with_pipe_key: bool,
    /// How the fixed keyboard layouts type.
    pub fixed_typing_style: FixedTypingStyle,
    /// Whether the old-style Reph is enabled.
    pub old_style_reph: bool,
    /// Whether vowels form automatically.
    pub automatic_vowel_forming: bool,
    /// Whether Chandra's position is corrected automatically.
    pub fix_chandra: bool,
    /// Whether the number pad types Bangla digits.
    pub bangla_number_pad: bool,
    /// Whether output is ANSI rather than Unicode.
    pub output_as_ansi: bool,
    /// Which windows a mode change applies to.
    pub mode_switch_scope: ModeSwitchScope,
    /// Whether the hotkeys are shown on the Top Bar's menus.
    pub show_hotkeys_on_menu: bool,
    /// Whether ANSI mode shows a warning.
    pub show_ansi_warning: bool,
    /// Whether Ctrl+Alt+V switches to Unicode mode.
    pub ctrl_alt_v_unicode: bool,
    /// Whether Ctrl+Alt+B switches to ANSI mode.
    pub ctrl_alt_b_ansi: bool,
    /// Whether Caps Lock is ignored while typing Bangla.
    pub ignore_caps_lock: bool,

    /// Whether the first-run startup wizard is shown.
    ///
    /// The original stores the negative (`DontShowStartupWizard`, live `NO`);
    /// this build stores the positive, so `true` means "the wizard shows" and a
    /// field that is missing from an older file reads the same way a first run
    /// behaves.
    pub show_startup_wizard: bool,
    /// Whether the UI follows the operating system's theme or forces one.
    pub app_theme: AppTheme,
    /// Whether a keyboard layout change shows a notification.
    pub show_layout_switch_notification: bool,
    /// Whether switching between Unicode and ANSI shows a notification.
    pub show_ansi_switch_notification: bool,
    /// The key that cycles the ANSI encoding (`AnsiVersionSwitchKey`).
    ///
    /// Like every other hotkey it is a key **name**, not an index into a list
    /// (R-D49): `"CTRL + SHIFT + F12"` in an original profile and the combo's
    /// own spelling both name the same key.
    pub hotkey_ansi_version_switch: String,
    /// Whether the phonetic preview window follows the caret.
    pub follow_caret: bool,
    /// Whether the candidate the user picked is remembered.
    pub save_candidate: bool,
    /// Whether a typed word is added to the phonetic dictionary.
    pub add_to_phonetic_dict: bool,
    /// Whether the caret sniffer is enabled for the fixed layouts.
    pub caret_sniffer: bool,
    /// The ANSI encoding's id.
    ///
    /// The original's `AnsiVersion` names a file (`V5 (SRV & Samit & TopType)`);
    /// this build stores the id of a discovered `.AvroEnco` file — its leading
    /// version token, lowercased (`"v5"`) — so a reordering of the directory
    /// cannot change what a saved setting means. [`ansi_version_ids`] is what
    /// turns a directory into these ids and the labels the dialog shows.
    pub ansi_version: String,
    /// Whether the original's Unicode toggle shortcut is enabled
    /// (`UnicodeToggleShortcut`, live `NO`).
    pub unicode_toggle_shortcut: bool,
    /// Whether the original's ANSI toggle shortcut is enabled
    /// (`ANSIToggleShortcut`, live `NO`).
    pub ansi_toggle_shortcut: bool,
    /// The label of the layout the Layout Viewer opens with
    /// (`DefaultLayout`).
    ///
    /// It is a layout's label rather than one of this build's ids because the
    /// originals are `Keyboard Layouts\*.avrolayout` files discovered from a
    /// directory (`topbar::discover_layouts`), exactly like the ANSI list.
    pub default_layout: String,
    /// Whether the Layout Viewer stays above other windows
    /// (`ShowLayoutOnTop`).
    pub show_layout_on_top: bool,
    /// The Layout Viewer's size as a percentage of its natural size
    /// (`LayoutViewerSize`, live `80%`), `25..=200`.
    pub layout_viewer_size: u8,
    /// How many times the tray hint shows, `0..=10` (`TrayHintShowTimes`).
    pub tray_hint_show_times: u8,
    /// How many times the Top Bar's hint shows, `0..=10` (`TopHintShowTimes`).
    pub top_hint_show_times: u8,
    /// Whether the bar snaps to the top edge of the monitor it is dragged over.
    ///
    /// This is **this project's own addition** and has no registry key: the
    /// original's bar never leaves `y = 0` (`docs/REVERSE_ENGINEERING.md` §2),
    /// so it has no option to turn the lock off. The Rust build keeps
    /// free-floating available and makes the 20px snap a choice instead.
    pub snap_to_top: bool,
    /// Whether the bar stays above other windows.
    ///
    /// **This project's own addition**, like [`Self::snap_to_top`]: the
    /// original is always topmost and offers no switch, so a profile written by
    /// it says nothing about this field.
    pub topbar_always_on_top: bool,
}

impl Default for DialogSettings {
    fn default() -> Self {
        Self {
            // The reference dialog opens with these two switched on, and with
            // "UI mode used last time" chosen.
            start_with_windows: true,
            show_splash: true,
            startup_run_mode: StartupRunMode::LastUsed,
            auto_check_updates: true,
            include_prerelease: false,
            close_button_mode: CloseButtonMode::Ask,
            semi_transparent: true,
            // 80 per cent: the original's own live `TopBarTransparencyLevel`
            // (`docs/REVERSE_ENGINEERING.md` §2), not the mock-up's 114 of 255.
            transparency_level: 80,
            skin: String::from("none"),
            theme: ThemeChoice::Default,
            hotkey_mode_switch: String::from("F9"),
            hotkey_output_toggle: String::from("F8"),
            hotkey_spell_checker: String::from("F7"),
            hotkey_text_converter: String::from("F6"),
            hotkey_layout_switcher: String::from("F5"),
            locale_follows_mode: false,
            // Bangladesh, not India: the word lists this project ships
            // (`upodesh`, the corpus's own data) are Bangladeshi.
            bangla_locale: BanglaLocale::Bangladesh,
            show_preview_window: true,
            phonetic_suggestion_mode: SuggestionMode::Dictionary,
            tab_browses_suggestions: true,
            remember_hint_choice: true,
            auto_correct: true,
            jo_nukta_shift_j: true,
            dot_with_pipe_key: false,
            fixed_typing_style: FixedTypingStyle::Modern,
            old_style_reph: true,
            automatic_vowel_forming: true,
            fix_chandra: true,
            bangla_number_pad: true,
            output_as_ansi: false,
            mode_switch_scope: ModeSwitchScope::Global,
            show_hotkeys_on_menu: false,
            show_ansi_warning: false,
            ctrl_alt_v_unicode: true,
            ctrl_alt_b_ansi: false,
            ignore_caps_lock: true,

            // The original's live values, where it has one: a new profile shows
            // the startup wizard (`DontShowStartupWizard` is `NO`), follows
            // Windows' theme (`WINDOWS`), shows both switch notifications and
            // follows the caret, and saves the candidate and the dictionary
            // word. `AnsiVersion` names the fifth encoding, `DefaultLayout` the
            // Layout Viewer's default, and both hints show twice.
            show_startup_wizard: true,
            app_theme: AppTheme::Windows,
            show_layout_switch_notification: true,
            show_ansi_switch_notification: true,
            hotkey_ansi_version_switch: String::from("CTRL + SHIFT + F12"),
            follow_caret: true,
            save_candidate: true,
            add_to_phonetic_dict: true,
            caret_sniffer: true,
            ansi_version: String::from("v5"),
            unicode_toggle_shortcut: false,
            ansi_toggle_shortcut: false,
            default_layout: String::from("Avro Phonetic (English to Bangla)"),
            show_layout_on_top: true,
            layout_viewer_size: 80,
            tray_hint_show_times: 2,
            top_hint_show_times: 2,
            // Both of these are this build's own options and default to the
            // original's own behaviour: the bar snaps and is always on top.
            snap_to_top: true,
            topbar_always_on_top: true,
        }
    }
}

/// The shell's settings file: `%APPDATA%\Avro\settings.json`.
///
/// `None` means the profile has no roaming folder, and then the dialog simply
/// has no options to remember.
#[must_use]
pub fn settings_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .map(|dir| dir.join("Avro").join("settings.json"))
}

/// The options stored in `path`, or the defaults.
///
/// A missing file, a file that is not JSON, a `dialog` value that is not an
/// object, and a field of the wrong shape each cost only that field.
#[must_use]
pub fn load(path: &Path) -> DialogSettings {
    let Ok(text) = fs::read_to_string(path) else {
        return DialogSettings::default();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return DialogSettings::default();
    };
    settings_in(&value)
}

/// Writes `settings` into `path`, merging with what is already there.
///
/// Every key outside `dialog` is kept, and so is every key inside it that this
/// version does not own. The write goes to a temporary file and is renamed over
/// the target, so a crash cannot leave half a settings file behind.
///
/// # Errors
///
/// [`io::Error`] when the folder or the file cannot be written.
pub fn save(path: &Path, settings: &DialogSettings) -> io::Result<()> {
    let mut value = fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_else(|| Value::Object(Map::new()));

    if !value.is_object() {
        value = Value::Object(Map::new());
    }
    if let Some(root) = value.as_object_mut() {
        // Read the existing `dialog` object and edit it in place: replacing it
        // would delete a field this build does not know about.
        let entry = root
            .entry(KEY.to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        if let Some(dialog) = entry.as_object_mut() {
            write_fields(dialog, settings);
        }
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut text = serde_json::to_string_pretty(&value).map_err(io::Error::other)?;
    text.push('\n');
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, text)?;
    fs::rename(&temp, path)
}

/// The options in a parsed settings file.
fn settings_in(value: &Value) -> DialogSettings {
    let entry = value.get(KEY).and_then(Value::as_object);
    let defaults = DialogSettings::default();
    DialogSettings {
        start_with_windows: flag(entry, "start_with_windows", defaults.start_with_windows),
        show_splash: flag(entry, "show_splash", defaults.show_splash),
        startup_run_mode: choice(
            entry,
            "startup_run_mode",
            StartupRunMode::parse,
            defaults.startup_run_mode,
        ),
        auto_check_updates: flag(entry, "auto_check_updates", defaults.auto_check_updates),
        include_prerelease: flag(entry, "include_prerelease", defaults.include_prerelease),
        close_button_mode: choice(
            entry,
            "close_button_mode",
            CloseButtonMode::parse,
            defaults.close_button_mode,
        ),
        semi_transparent: flag(entry, "semi_transparent", defaults.semi_transparent),
        transparency_level: level(entry, "transparency_level", defaults.transparency_level),
        skin: text(entry, "skin", &defaults.skin),
        theme: choice(entry, "theme", ThemeChoice::parse, defaults.theme),
        hotkey_mode_switch: text(entry, "hotkey_mode_switch", &defaults.hotkey_mode_switch),
        hotkey_output_toggle: text(
            entry,
            "hotkey_output_toggle",
            &defaults.hotkey_output_toggle,
        ),
        hotkey_spell_checker: text(
            entry,
            "hotkey_spell_checker",
            &defaults.hotkey_spell_checker,
        ),
        hotkey_text_converter: text(
            entry,
            "hotkey_text_converter",
            &defaults.hotkey_text_converter,
        ),
        hotkey_layout_switcher: text(
            entry,
            "hotkey_layout_switcher",
            &defaults.hotkey_layout_switcher,
        ),
        locale_follows_mode: flag(entry, "locale_follows_mode", defaults.locale_follows_mode),
        bangla_locale: choice(
            entry,
            "bangla_locale",
            BanglaLocale::parse,
            defaults.bangla_locale,
        ),
        show_preview_window: flag(entry, "show_preview_window", defaults.show_preview_window),
        phonetic_suggestion_mode: choice(
            entry,
            "phonetic_suggestion_mode",
            SuggestionMode::parse,
            defaults.phonetic_suggestion_mode,
        ),
        tab_browses_suggestions: flag(
            entry,
            "tab_browses_suggestions",
            defaults.tab_browses_suggestions,
        ),
        remember_hint_choice: flag(entry, "remember_hint_choice", defaults.remember_hint_choice),
        auto_correct: flag(entry, "auto_correct", defaults.auto_correct),
        jo_nukta_shift_j: flag(entry, "jo_nukta_shift_j", defaults.jo_nukta_shift_j),
        dot_with_pipe_key: flag(entry, "dot_with_pipe_key", defaults.dot_with_pipe_key),
        fixed_typing_style: choice(
            entry,
            "fixed_typing_style",
            FixedTypingStyle::parse,
            defaults.fixed_typing_style,
        ),
        old_style_reph: flag(entry, "old_style_reph", defaults.old_style_reph),
        automatic_vowel_forming: flag(
            entry,
            "automatic_vowel_forming",
            defaults.automatic_vowel_forming,
        ),
        fix_chandra: flag(entry, "fix_chandra", defaults.fix_chandra),
        bangla_number_pad: flag(entry, "bangla_number_pad", defaults.bangla_number_pad),
        output_as_ansi: flag(entry, "output_as_ansi", defaults.output_as_ansi),
        mode_switch_scope: choice(
            entry,
            "mode_switch_scope",
            ModeSwitchScope::parse,
            defaults.mode_switch_scope,
        ),
        show_hotkeys_on_menu: flag(entry, "show_hotkeys_on_menu", defaults.show_hotkeys_on_menu),
        show_ansi_warning: flag(entry, "show_ansi_warning", defaults.show_ansi_warning),
        ctrl_alt_v_unicode: flag(entry, "ctrl_alt_v_unicode", defaults.ctrl_alt_v_unicode),
        ctrl_alt_b_ansi: flag(entry, "ctrl_alt_b_ansi", defaults.ctrl_alt_b_ansi),
        ignore_caps_lock: flag(entry, "ignore_caps_lock", defaults.ignore_caps_lock),
        show_startup_wizard: flag(entry, "show_startup_wizard", defaults.show_startup_wizard),
        app_theme: choice(entry, "app_theme", AppTheme::parse, defaults.app_theme),
        show_layout_switch_notification: flag(
            entry,
            "show_layout_switch_notification",
            defaults.show_layout_switch_notification,
        ),
        show_ansi_switch_notification: flag(
            entry,
            "show_ansi_switch_notification",
            defaults.show_ansi_switch_notification,
        ),
        hotkey_ansi_version_switch: text(
            entry,
            "hotkey_ansi_version_switch",
            &defaults.hotkey_ansi_version_switch,
        ),
        follow_caret: flag(entry, "follow_caret", defaults.follow_caret),
        save_candidate: flag(entry, "save_candidate", defaults.save_candidate),
        add_to_phonetic_dict: flag(entry, "add_to_phonetic_dict", defaults.add_to_phonetic_dict),
        caret_sniffer: flag(entry, "caret_sniffer", defaults.caret_sniffer),
        ansi_version: text(entry, "ansi_version", &defaults.ansi_version),
        unicode_toggle_shortcut: flag(
            entry,
            "unicode_toggle_shortcut",
            defaults.unicode_toggle_shortcut,
        ),
        ansi_toggle_shortcut: flag(entry, "ansi_toggle_shortcut", defaults.ansi_toggle_shortcut),
        default_layout: text(entry, "default_layout", &defaults.default_layout),
        show_layout_on_top: flag(entry, "show_layout_on_top", defaults.show_layout_on_top),
        layout_viewer_size: percent(
            entry,
            "layout_viewer_size",
            defaults.layout_viewer_size,
            25,
            200,
        ),
        tray_hint_show_times: percent(
            entry,
            "tray_hint_show_times",
            defaults.tray_hint_show_times,
            0,
            10,
        ),
        top_hint_show_times: percent(
            entry,
            "top_hint_show_times",
            defaults.top_hint_show_times,
            0,
            10,
        ),
        snap_to_top: flag(entry, "snap_to_top", defaults.snap_to_top),
        topbar_always_on_top: flag(entry, "topbar_always_on_top", defaults.topbar_always_on_top),
    }
}

/// Writes every field into a `dialog` object.
fn write_fields(dialog: &mut Map<String, Value>, settings: &DialogSettings) {
    dialog.insert(
        String::from("start_with_windows"),
        json!(settings.start_with_windows),
    );
    dialog.insert(String::from("show_splash"), json!(settings.show_splash));
    dialog.insert(
        String::from("startup_run_mode"),
        json!(settings.startup_run_mode.as_str()),
    );
    dialog.insert(
        String::from("auto_check_updates"),
        json!(settings.auto_check_updates),
    );
    dialog.insert(
        String::from("include_prerelease"),
        json!(settings.include_prerelease),
    );
    dialog.insert(
        String::from("close_button_mode"),
        json!(settings.close_button_mode.as_str()),
    );
    dialog.insert(
        String::from("semi_transparent"),
        json!(settings.semi_transparent),
    );
    dialog.insert(
        String::from("transparency_level"),
        json!(settings.transparency_level),
    );
    dialog.insert(String::from("skin"), json!(settings.skin));
    dialog.insert(String::from("theme"), json!(settings.theme.as_str()));
    dialog.insert(
        String::from("hotkey_mode_switch"),
        json!(settings.hotkey_mode_switch),
    );
    dialog.insert(
        String::from("hotkey_output_toggle"),
        json!(settings.hotkey_output_toggle),
    );
    dialog.insert(
        String::from("hotkey_spell_checker"),
        json!(settings.hotkey_spell_checker),
    );
    dialog.insert(
        String::from("hotkey_text_converter"),
        json!(settings.hotkey_text_converter),
    );
    dialog.insert(
        String::from("hotkey_layout_switcher"),
        json!(settings.hotkey_layout_switcher),
    );
    dialog.insert(
        String::from("locale_follows_mode"),
        json!(settings.locale_follows_mode),
    );
    dialog.insert(
        String::from("bangla_locale"),
        json!(settings.bangla_locale.as_str()),
    );
    dialog.insert(
        String::from("show_preview_window"),
        json!(settings.show_preview_window),
    );
    dialog.insert(
        String::from("phonetic_suggestion_mode"),
        json!(settings.phonetic_suggestion_mode.as_str()),
    );
    dialog.insert(
        String::from("tab_browses_suggestions"),
        json!(settings.tab_browses_suggestions),
    );
    dialog.insert(
        String::from("remember_hint_choice"),
        json!(settings.remember_hint_choice),
    );
    dialog.insert(String::from("auto_correct"), json!(settings.auto_correct));
    dialog.insert(
        String::from("jo_nukta_shift_j"),
        json!(settings.jo_nukta_shift_j),
    );
    dialog.insert(
        String::from("dot_with_pipe_key"),
        json!(settings.dot_with_pipe_key),
    );
    dialog.insert(
        String::from("fixed_typing_style"),
        json!(settings.fixed_typing_style.as_str()),
    );
    dialog.insert(
        String::from("old_style_reph"),
        json!(settings.old_style_reph),
    );
    dialog.insert(
        String::from("automatic_vowel_forming"),
        json!(settings.automatic_vowel_forming),
    );
    dialog.insert(String::from("fix_chandra"), json!(settings.fix_chandra));
    dialog.insert(
        String::from("bangla_number_pad"),
        json!(settings.bangla_number_pad),
    );
    dialog.insert(
        String::from("output_as_ansi"),
        json!(settings.output_as_ansi),
    );
    dialog.insert(
        String::from("mode_switch_scope"),
        json!(settings.mode_switch_scope.as_str()),
    );
    dialog.insert(
        String::from("show_hotkeys_on_menu"),
        json!(settings.show_hotkeys_on_menu),
    );
    dialog.insert(
        String::from("show_ansi_warning"),
        json!(settings.show_ansi_warning),
    );
    dialog.insert(
        String::from("ctrl_alt_v_unicode"),
        json!(settings.ctrl_alt_v_unicode),
    );
    dialog.insert(
        String::from("ctrl_alt_b_ansi"),
        json!(settings.ctrl_alt_b_ansi),
    );
    dialog.insert(
        String::from("ignore_caps_lock"),
        json!(settings.ignore_caps_lock),
    );
    dialog.insert(
        String::from("show_startup_wizard"),
        json!(settings.show_startup_wizard),
    );
    dialog.insert(
        String::from("app_theme"),
        json!(settings.app_theme.as_str()),
    );
    dialog.insert(
        String::from("show_layout_switch_notification"),
        json!(settings.show_layout_switch_notification),
    );
    dialog.insert(
        String::from("show_ansi_switch_notification"),
        json!(settings.show_ansi_switch_notification),
    );
    dialog.insert(
        String::from("hotkey_ansi_version_switch"),
        json!(settings.hotkey_ansi_version_switch),
    );
    dialog.insert(String::from("follow_caret"), json!(settings.follow_caret));
    dialog.insert(
        String::from("save_candidate"),
        json!(settings.save_candidate),
    );
    dialog.insert(
        String::from("add_to_phonetic_dict"),
        json!(settings.add_to_phonetic_dict),
    );
    dialog.insert(String::from("caret_sniffer"), json!(settings.caret_sniffer));
    dialog.insert(String::from("ansi_version"), json!(settings.ansi_version));
    dialog.insert(
        String::from("unicode_toggle_shortcut"),
        json!(settings.unicode_toggle_shortcut),
    );
    dialog.insert(
        String::from("ansi_toggle_shortcut"),
        json!(settings.ansi_toggle_shortcut),
    );
    dialog.insert(
        String::from("default_layout"),
        json!(settings.default_layout),
    );
    dialog.insert(
        String::from("show_layout_on_top"),
        json!(settings.show_layout_on_top),
    );
    dialog.insert(
        String::from("layout_viewer_size"),
        json!(settings.layout_viewer_size),
    );
    dialog.insert(
        String::from("tray_hint_show_times"),
        json!(settings.tray_hint_show_times),
    );
    dialog.insert(
        String::from("top_hint_show_times"),
        json!(settings.top_hint_show_times),
    );
    dialog.insert(String::from("snap_to_top"), json!(settings.snap_to_top));
    dialog.insert(
        String::from("topbar_always_on_top"),
        json!(settings.topbar_always_on_top),
    );
}

/// A flag from the file, or `fallback` when it is missing or not a boolean.
fn flag(dialog: Option<&Map<String, Value>>, key: &str, fallback: bool) -> bool {
    dialog
        .and_then(|dialog| dialog.get(key))
        .and_then(Value::as_bool)
        .unwrap_or(fallback)
}

/// A string from the file, or `fallback` when it is missing, not a string, or
/// empty after trimming.
fn text(dialog: Option<&Map<String, Value>>, key: &str, fallback: &str) -> String {
    dialog
        .and_then(|dialog| dialog.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map_or_else(|| String::from(fallback), str::to_owned)
}

/// A closed option from the file, or `fallback` when it is missing or names
/// nothing this build knows.
fn choice<T: Copy>(
    dialog: Option<&Map<String, Value>>,
    key: &str,
    parse: fn(&str) -> Option<T>,
    fallback: T,
) -> T {
    dialog
        .and_then(|dialog| dialog.get(key))
        .and_then(Value::as_str)
        .and_then(parse)
        .unwrap_or(fallback)
}

/// The transparency level from the file, clamped to `0..=100` per cent.
///
/// The original's `TopBarTransparencyLevel` is a percentage, not the `0..=255`
/// the mock-up drew (`docs/REVERSE_ENGINEERING.md` §2), so `80` is 80 % here.
/// A hand-edited `900` is a typo, not a reason to fail: it reads as fully
/// opaque, which is what the user meant.
fn level(dialog: Option<&Map<String, Value>>, key: &str, fallback: u8) -> u8 {
    percent(dialog, key, fallback, 0, 100)
}

/// A whole number from the file, clamped to `minimum..=maximum`.
///
/// Used for the options the original stores as numbers with a known domain
/// (`TopBarTransparencyLevel` 0–100, `LayoutViewerSize` 25–200 and the two hint
/// counters 0–10). A value outside the domain is a hand edit, so the nearest
/// legal one is the user's meaning; a value that is not a number at all costs
/// only that field, which falls back to the documented default like any other
/// damaged field.
fn percent(
    dialog: Option<&Map<String, Value>>,
    key: &str,
    fallback: u8,
    minimum: u8,
    maximum: u8,
) -> u8 {
    dialog
        .and_then(|dialog| dialog.get(key))
        .and_then(Value::as_u64)
        .map_or(fallback, |value| {
            u8::try_from(value.clamp(u64::from(minimum), u64::from(maximum))).unwrap_or(fallback)
        })
}

/// The extension the original's ANSI encodings carry, lowercased for the
/// comparison because a Windows file name is case-insensitive.
const ANSI_EXTENSION: &str = ".avroenco";

/// The directory the original keeps its ANSI encodings in.
///
/// `AVRO_ANSI_DIR` is a harness seam, like `AVRO_LAYOUT_DIR` and
/// `AVRO_SKIN_DIR`: it makes one directory the whole encoding world, so a test
/// or a demo never depends on the machine's install. Without it the original's
/// own folder is used, because the `.AvroEnco` files are its data
/// (`docs/REVERSE_ENGINEERING.md` §1).
#[must_use]
pub fn ansi_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("AVRO_ANSI_DIR").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("PROGRAMDATA")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .map(|dir| dir.join("Avro Keyboard").join("AnsiMapping"))
}

/// The ANSI encodings in `dir`, as the id the settings file stores and the
/// label the dialog shows, sorted by label.
///
/// The original's `AnsiVersion` names a file (`V5 (SRV & Samit & TopType)`),
/// and the files are data, not an enum: the selector has to be built from the
/// directory (`docs/REVERSE_ENGINEERING.md` §2). The label is the file's own
/// name without `.AvroEnco` — the original's own spelling — while the id is the
/// leading version token lowercased (`v5`), so a reordering of the directory
/// cannot change what a saved id means.
///
/// Two files whose leading version is the same would share an id; the first in
/// label order is kept, because an id has to name exactly one encoding. A
/// missing directory, or one with no `.AvroEnco` files, yields an empty list,
/// and the dialog then keeps its documented default.
#[must_use]
pub fn ansi_version_ids(dir: &Path) -> Vec<(String, String)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut versions: Vec<(String, String)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let label = ansi_label(name.to_str()?)?;
            Some((ansi_id(label), String::from(label)))
        })
        .collect();
    versions.sort_by_key(|(_, label)| label.to_lowercase());
    versions.dedup_by(|left, right| left.0 == right.0);
    versions
}

/// The label a file name names, or `None` when it is not an ANSI encoding.
fn ansi_label(name: &str) -> Option<&str> {
    name.to_ascii_lowercase()
        .ends_with(ANSI_EXTENSION)
        .then(|| &name[..name.len() - ANSI_EXTENSION.len()])
}

/// The id an encoding's label is stored under.
///
/// `V5 (SRV & Samit & TopType)` becomes `v5`; a file that does not start with a
/// version token keeps its own label lowercased, which is still a stable id for
/// that file.
fn ansi_id(label: &str) -> String {
    let token = label.split_whitespace().next().unwrap_or_default();
    let digits = token
        .strip_prefix('V')
        .or_else(|| token.strip_prefix('v'))
        .unwrap_or_default();
    if !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) {
        format!("v{digits}")
    } else {
        label.trim().to_lowercase()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A folder that starts empty and is removed by the test that made it.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("avro-dialog-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// Options where no field holds its default, so a field that is not saved,
    /// not loaded, or not bridged shows up as a difference.
    pub(crate) fn everything_changed() -> DialogSettings {
        DialogSettings {
            start_with_windows: false,
            show_splash: false,
            startup_run_mode: StartupRunMode::Tray,
            auto_check_updates: false,
            include_prerelease: true,
            close_button_mode: CloseButtonMode::Exit,
            semi_transparent: false,
            transparency_level: 55,
            skin: String::from("aero7-dark"),
            theme: ThemeChoice::Dark,
            hotkey_mode_switch: String::from("F12"),
            hotkey_output_toggle: String::from("F9"),
            hotkey_spell_checker: String::from("F2"),
            hotkey_text_converter: String::from("F3"),
            hotkey_layout_switcher: String::from("F4"),
            locale_follows_mode: true,
            bangla_locale: BanglaLocale::Assamese,
            show_preview_window: false,
            phonetic_suggestion_mode: SuggestionMode::ClassicOnly,
            tab_browses_suggestions: false,
            remember_hint_choice: false,
            auto_correct: false,
            jo_nukta_shift_j: false,
            dot_with_pipe_key: true,
            fixed_typing_style: FixedTypingStyle::Old,
            old_style_reph: false,
            automatic_vowel_forming: false,
            fix_chandra: false,
            bangla_number_pad: false,
            output_as_ansi: true,
            mode_switch_scope: ModeSwitchScope::PerWindow,
            show_hotkeys_on_menu: true,
            show_ansi_warning: true,
            ctrl_alt_v_unicode: false,
            ctrl_alt_b_ansi: true,
            ignore_caps_lock: false,
            show_startup_wizard: false,
            app_theme: AppTheme::Dark,
            show_layout_switch_notification: false,
            show_ansi_switch_notification: false,
            hotkey_ansi_version_switch: String::from("F11"),
            follow_caret: false,
            save_candidate: false,
            add_to_phonetic_dict: false,
            caret_sniffer: false,
            ansi_version: String::from("v7"),
            unicode_toggle_shortcut: true,
            ansi_toggle_shortcut: true,
            default_layout: String::from("Bijoy Layout"),
            show_layout_on_top: false,
            layout_viewer_size: 150,
            tray_hint_show_times: 0,
            top_hint_show_times: 9,
            snap_to_top: false,
            topbar_always_on_top: false,
        }
    }

    #[test]
    fn every_option_survives_a_save_and_a_load() {
        let dir = folder("round-trip");
        let path = dir.join("settings.json");
        assert_eq!(
            load(&path),
            DialogSettings::default(),
            "no file, no options"
        );

        // Every field is non-default, so a field this module forgets to write
        // or to read back lands on its default and fails this comparison.
        save(&path, &everything_changed()).expect("written");
        assert_eq!(load(&path), everything_changed());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_choice_round_trips_its_id_and_its_index() {
        macro_rules! assert_round_trip {
            ($($name:ident),+ $(,)?) => {$(
                for option in $name::ALL {
                    assert_eq!($name::parse(option.as_str()), Some(*option), "{}", option.as_str());
                    assert_eq!($name::from_index(option.index()), Some(*option));
                }
                assert_eq!($name::from_index(-1), None);
                assert_eq!($name::from_index($name::ALL.len() as i32), None);
                assert_eq!($name::parse("not-an-option"), None);
            )+};
        }
        assert_round_trip!(
            StartupRunMode,
            CloseButtonMode,
            ThemeChoice,
            BanglaLocale,
            SuggestionMode,
            FixedTypingStyle,
            ModeSwitchScope,
            AppTheme,
        );
    }

    #[test]
    fn the_defaults_are_the_documented_ones() {
        // A change here is a change to what a fresh profile reads as, so it has
        // to be deliberate: this test is the place where that shows up.
        let defaults = DialogSettings::default();
        assert!(defaults.start_with_windows);
        assert!(defaults.show_splash);
        assert_eq!(defaults.startup_run_mode, StartupRunMode::LastUsed);
        assert!(defaults.auto_check_updates);
        assert!(!defaults.include_prerelease);
        assert_eq!(defaults.close_button_mode, CloseButtonMode::Ask);
        assert!(defaults.semi_transparent);
        // The original's own scale: 80 per cent, not the mock-up's 114 of 255.
        assert_eq!(defaults.transparency_level, 80);
        assert_eq!(defaults.skin, "none");
        assert_eq!(defaults.theme, ThemeChoice::Default);
        assert_eq!(defaults.bangla_locale, BanglaLocale::Bangladesh);
        assert_eq!(
            defaults.phonetic_suggestion_mode,
            SuggestionMode::Dictionary
        );
        assert_eq!(defaults.fixed_typing_style, FixedTypingStyle::Modern);
        assert_eq!(defaults.mode_switch_scope, ModeSwitchScope::Global);
        assert!(!defaults.output_as_ansi);
        assert!(defaults.ignore_caps_lock);
        // The options the registry's live values give a name to.
        assert!(defaults.show_startup_wizard);
        assert_eq!(defaults.app_theme, AppTheme::Windows);
        assert!(defaults.show_layout_switch_notification);
        assert!(defaults.show_ansi_switch_notification);
        assert_eq!(defaults.hotkey_ansi_version_switch, "CTRL + SHIFT + F12");
        assert!(defaults.follow_caret);
        assert!(defaults.save_candidate);
        assert!(defaults.add_to_phonetic_dict);
        assert!(defaults.caret_sniffer);
        assert_eq!(defaults.ansi_version, "v5");
        assert!(!defaults.unicode_toggle_shortcut);
        assert!(!defaults.ansi_toggle_shortcut);
        assert_eq!(defaults.default_layout, "Avro Phonetic (English to Bangla)");
        assert!(defaults.show_layout_on_top);
        assert_eq!(defaults.layout_viewer_size, 80);
        assert_eq!(defaults.tray_hint_show_times, 2);
        assert_eq!(defaults.top_hint_show_times, 2);
        // This build's own two additions.
        assert!(defaults.snap_to_top);
        assert!(defaults.topbar_always_on_top);
    }

    #[test]
    fn saving_the_dialog_does_not_delete_the_bar_or_the_theme() {
        // The defect this merge exists to prevent: a save that replaces the
        // whole file would drop every key the dialog does not own.
        let dir = folder("merge");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(
            &path,
            r#"{"theme": "dark", "topbar": {"x": 1180, "y": 0},
                "dialog": {"future_option": 1}}"#,
        )
        .unwrap();

        save(&path, &DialogSettings::default()).expect("written");

        let text = fs::read_to_string(&path).unwrap();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["theme"], "dark", "a key outside `dialog` is kept");
        assert_eq!(value["topbar"]["x"], 1180, "the bar's position is kept");
        assert_eq!(
            value["dialog"]["future_option"], 1,
            "a key inside it is kept too",
        );
        assert_eq!(value["dialog"]["show_splash"], true);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_partial_file_keeps_the_defaults_for_what_it_does_not_name() {
        let dir = folder("partial");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"dialog": {"theme": "light"}}"#).unwrap();

        let loaded = load(&path);
        assert_eq!(loaded.theme, ThemeChoice::Light);
        assert!(loaded.start_with_windows);
        assert_eq!(loaded.skin, "none");
        assert_eq!(loaded.bangla_locale, BanglaLocale::Bangladesh);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_settings_file_reads_as_defaults_and_is_repaired() {
        let dir = folder("broken");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        for text in [
            "not json",
            "[]",
            r#"{"dialog": "left"}"#,
            r#"{"dialog": {"show_splash": "yes"}}"#,
            r#"{"dialog": {"theme": 7}}"#,
            r#"{"dialog": {"skin": 7}}"#,
            r#"{"dialog": {"hotkey_mode_switch": "  "}}"#,
        ] {
            fs::write(&path, text).unwrap();
            assert_eq!(load(&path), DialogSettings::default(), "{text}");
        }

        save(&path, &everything_changed()).unwrap();
        assert_eq!(load(&path), everything_changed());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unknown_option_reads_as_the_default_rather_than_failing() {
        let dir = folder("unknown");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(
            &path,
            r#"{"dialog": {"startup_run_mode": "from-the-future",
                            "close_button_mode": "explode",
                            "theme": "solarized"}}"#,
        )
        .unwrap();

        let loaded = load(&path);
        assert_eq!(loaded.startup_run_mode, StartupRunMode::LastUsed);
        assert_eq!(loaded.close_button_mode, CloseButtonMode::Ask);
        assert_eq!(loaded.theme, ThemeChoice::Default);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_numbers_outside_their_domains_are_clamped() {
        let dir = folder("clamp");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");

        fs::write(&path, r#"{"dialog": {"transparency_level": 900}}"#).unwrap();
        assert_eq!(load(&path).transparency_level, 100);
        fs::write(&path, r#"{"dialog": {"transparency_level": 0}}"#).unwrap();
        assert_eq!(load(&path).transparency_level, 0);
        fs::write(&path, r#"{"dialog": {"transparency_level": -3}}"#).unwrap();
        assert_eq!(
            load(&path).transparency_level,
            80,
            "a negative number is not a level at all",
        );

        // The Layout Viewer's size is a percentage of its natural size, 25–200.
        fs::write(&path, r#"{"dialog": {"layout_viewer_size": 900}}"#).unwrap();
        assert_eq!(load(&path).layout_viewer_size, 200);
        fs::write(&path, r#"{"dialog": {"layout_viewer_size": 3}}"#).unwrap();
        assert_eq!(load(&path).layout_viewer_size, 25);
        // The two hint counters show at most ten times.
        fs::write(
            &path,
            r#"{"dialog": {"tray_hint_show_times": 11, "top_hint_show_times": 0}}"#,
        )
        .unwrap();
        assert_eq!(load(&path).tray_hint_show_times, 10);
        assert_eq!(load(&path).top_hint_show_times, 0);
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

    #[test]
    fn the_ansi_encodings_are_discovered_as_ids_and_labels() {
        // The ANSI encodings are data files, not an enum, so the only way to
        // offer them is to read the directory the original keeps them in
        // (`docs/REVERSE_ENGINEERING.md` §2).
        let dir = folder("ansi");
        fs::create_dir_all(&dir).unwrap();
        for name in [
            "V1 (Avro & Bijoy 2003).AvroEnco",
            "V5 (SRV & Samit & TopType).AvroEnco",
            // A lowercased extension is still the same file on Windows.
            "V6 (BanglaPedia-Lekhoni).avroenco",
            "V7 (AdarshaLipi-Proshika).AvroEnco",
            // Not an encoding: ignored, and never offered.
            "readme.txt",
        ] {
            fs::write(dir.join(name), b"the settings file never parses these").unwrap();
        }

        let ids = ansi_version_ids(&dir);
        assert_eq!(
            ids,
            vec![
                (String::from("v1"), String::from("V1 (Avro & Bijoy 2003)")),
                (
                    String::from("v5"),
                    String::from("V5 (SRV & Samit & TopType)")
                ),
                (String::from("v6"), String::from("V6 (BanglaPedia-Lekhoni)"),),
                (
                    String::from("v7"),
                    String::from("V7 (AdarshaLipi-Proshika)"),
                ),
            ],
            "the list is the directory's .AvroEnco files, sorted by label, with the version as the id",
        );
        assert!(
            ansi_version_ids(&dir.join("missing")).is_empty(),
            "a missing directory offers nothing, and the dialog keeps its default",
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
