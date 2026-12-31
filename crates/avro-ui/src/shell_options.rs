//! The Top Bar's menus and the Settings dialog are two faces of one set of
//! options. [`menu_command`] maps a menu label to a change in
//! [`AvroSettingsState`]; [`apply_to_bar`] pushes that state into the bar.

use crate::external::{
    TOOL_LAYOUT_EDITOR, TOOL_SKIN_DESIGNER, TOOL_SPELL_CHECKER, TOOL_TEXT_CONVERTER,
};
use crate::settings_file::AvroSettingsState;

/// The project download page the update check falls back to opening.
pub const URL_UPDATE: &str = "https://github.com/raselrahmanrocky/Avro-Keyboard";
/// The resource repository the original's Resource Browser downloads from.
pub const URL_RESOURCES: &str = "https://github.com/raselrahmanrocky/Avro-Keyboard-Resource";
/// OmicronLab's Free Bangla Fonts page.
pub const URL_FONTS: &str = "https://www.omicronlab.com/go.php?id=4";
/// OmicronLab's Avro Keyboard page.
pub const URL_OMICRONLAB: &str = "https://www.omicronlab.com/go.php?id=2";
/// Avro's Telegram community.
pub const URL_TELEGRAM: &str = "https://t.me/AvroUsersCommunity";
/// Avro's Facebook community.
pub const URL_FACEBOOK: &str = "https://www.facebook.com/AvroCommunity";

/// What a Top Bar menu entry asked the shell to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// An option changed.
    Changed,
    /// Open the Settings dialog on this page.
    OpensSettings(i32),
    /// Open a web address.
    OpenUrl(&'static str),
    /// Launch a companion tool by its menu name.
    Launch(&'static str),
    /// Select an ANSI encoding row by its index in the discovered menu rows.
    SetAnsiEncoding(usize),
    /// Show the Information row for an ANSI encoding.
    AnsiInformation(usize),
    /// Export an ANSI encoding mapping.
    AnsiExport(usize),
    /// Delete an ANSI encoding mapping.
    AnsiDelete(usize),
    /// Import ANSI mapping files.
    AnsiImport,
    /// Open the ANSI mapping folder.
    AnsiLocate,
    /// Import a layout file into the layouts folder.
    LayoutImport,
    /// Nothing to do with the options.
    Other,
}

/// The title of the warning shown before switching to ANSI mode.
pub const ANSI_WARNING_TITLE: &str = "ANSI is not a recommended option!";
/// The body of the warning shown before switching to ANSI mode.
pub const ANSI_WARNING_TEXT: &str = "Are you sure you want to type in ANSI mode?\n\nANSI is an outdated technology for writing Bangla. Never use ANSI on websites, in databases, or wherever you need to sort Bangla text. At present Unicode is a much better choice for modern computing.\n\nChoose Yes to use ANSI anyway, or No to go back to Unicode.";

/// Whether a switch to ANSI should go ahead, asking only when "Show warning in
/// ANSI mode" is on.
pub fn confirm_ansi_switch(options: &AvroSettingsState) -> bool {
    !options.show_ansi_warning || crate::external::confirm(ANSI_WARNING_TITLE, ANSI_WARNING_TEXT)
}

/// The General page.
pub const GENERAL: i32 = 0;
/// The Global Hotkeys page.
pub const HOTKEYS: i32 = 2;
/// The Avro Phonetic page.
pub const PHONETIC: i32 = 4;
/// The Fixed Layouts page.
pub const FIXED: i32 = 5;

/// Applies the menu entry `label` to `options`.
pub fn menu_command(label: &str, options: &mut AvroSettingsState) -> Command {
    if let Some(index) = ansi_index(label) {
        if let Some(selected) = crate::settings_file::ansi_encoding_menu_labels().get(index) {
            options.ansi_encoding = selected.clone();
        }
        return Command::SetAnsiEncoding(index);
    }
    if let Some(rest) = label.strip_prefix("Information: ")
        && let Some(index) = ansi_index(rest)
    {
        return Command::AnsiInformation(index);
    }
    if let Some(rest) = label.strip_prefix("Export Mapping: ")
        && let Some(index) = ansi_index(rest)
    {
        return Command::AnsiExport(index);
    }
    if let Some(rest) = label.strip_prefix("Delete Mapping: ")
        && let Some(index) = ansi_index(rest)
    {
        return Command::AnsiDelete(index);
    }
    match label {
        "Options..." => return Command::OpensSettings(GENERAL),
        "Avro Phonetic Options"
        | "Edit/Import Auto Correct entries..."
        | "Edit Auto Correct entries" => {
            return Command::OpensSettings(PHONETIC);
        }
        "Fixed Keyboard Layout Options" => return Command::OpensSettings(FIXED),

        "Show Preview Window" => options.show_preview_window = !options.show_preview_window,
        "Dictionary mode" => options.phonetic_suggestion_mode = 0,
        "Character mode" => options.phonetic_suggestion_mode = 1,
        "Classic phonetic" => options.phonetic_suggestion_mode = 2,
        "Use Tab for suggestions" => options.use_tab_to_browse = !options.use_tab_to_browse,
        "Remember my choice" => options.remember_choice = !options.remember_choice,
        "Pipe key types Dot" => options.type_dot_with_pipe = !options.type_dot_with_pipe,
        "Jo+Nukta with Shift+J" => {
            options.type_jo_nukta_shift_j = !options.type_jo_nukta_shift_j;
        }
        "Enable Auto Correct" => options.enable_auto_correct = !options.enable_auto_correct,

        "Modern Style Typing" => options.fixed_typing_style = 0,
        "Old Style Typing" => options.fixed_typing_style = 1,
        "Old Style Reph" => {
            options.enable_old_style_reph = !options.enable_old_style_reph;
        }
        "Automatic Vowel Forming" => {
            options.enable_auto_vowel_forming = !options.enable_auto_vowel_forming;
        }
        "Automatically fix Chandrabindu position" => {
            options.auto_fix_chandra_position = !options.auto_fix_chandra_position;
        }
        "Bangla in NumberPad" => {
            options.enable_bangla_in_numpad = !options.enable_bangla_in_numpad;
        }

        "Output as Unicode" => options.output_as_ansi = false,
        "Output as ANSI" => options.output_as_ansi = true,
        "Ignore Caps Lock for Bangla typing" => {
            options.ignore_caps_lock = !options.ignore_caps_lock;
        }

        "Check for Update" => return Command::OpenUrl(URL_UPDATE),
        "Resources Management" => return Command::OpenUrl(URL_RESOURCES),
        "Free Bangla Fonts..." => return Command::OpenUrl(URL_FONTS),
        "www.OmicronLab.com" => return Command::OpenUrl(URL_OMICRONLAB),
        "Avro Community on Telegram" | "Telegram" => return Command::OpenUrl(URL_TELEGRAM),
        "Avro Community on Facebook" | "Facebook" => return Command::OpenUrl(URL_FACEBOOK),

        "Avro Text Converter" => return Command::Launch(TOOL_TEXT_CONVERTER),
        "Keyboard Layout Editor" => return Command::Launch(TOOL_LAYOUT_EDITOR),
        "Skin Designer" => return Command::Launch(TOOL_SKIN_DESIGNER),
        "Spell checker..." => return Command::Launch(TOOL_SPELL_CHECKER),

        "Import Mapping..." => return Command::AnsiImport,
        "Locate Mapping..." => return Command::AnsiLocate,

        "Import Layout..." => return Command::LayoutImport,

        _ => return Command::Other,
    }
    Command::Changed
}

/// Maps one of the six right-click actions on a menu row to a shell command.
pub fn context_command(action: &str, target: &str, kind: &str) -> Command {
    match action {
        "Check For Update" => Command::OpenUrl(URL_UPDATE),
        "Set Direct Shortcut" => Command::OpensSettings(HOTKEYS),
        _ if kind == "ansi" => {
            let Some(index) = ansi_index(target) else {
                return Command::Other;
            };
            match action {
                "Import" => Command::AnsiImport,
                "Locate" => Command::AnsiLocate,
                "Read Description" => Command::AnsiInformation(index),
                "Export" => Command::AnsiExport(index),
                "Delete" => Command::AnsiDelete(index),
                _ => Command::Other,
            }
        }
        _ => Command::Other,
    }
}

/// The index of an encoding row label in the currently discovered menu rows.
fn ansi_index(label: &str) -> Option<usize> {
    let wanted = label.trim();
    if wanted.is_empty() {
        return None;
    }
    crate::settings_file::ansi_encoding_menu_labels()
        .iter()
        .position(|entry| entry.eq_ignore_ascii_case(wanted))
}

/// Runs the menu commands that do not edit the dialog's options: web links,
/// companion tools, ANSI encoding choices and mapping actions. Returns true
/// when the command was handled.
#[cfg(feature = "topbar")]
#[must_use]
pub fn run_common_command(
    command: Command,
    bar: &crate::topbar::AvroTopBarController,
    path: Option<&std::path::Path>,
) -> bool {
    match command {
        Command::OpenUrl(url) => {
            let _ = crate::external::open_target(url);
            true
        }
        Command::Launch(tool) => {
            crate::external::launch_tool(tool);
            true
        }
        Command::SetAnsiEncoding(index) => {
            let labels = crate::settings_file::ansi_encoding_menu_labels();
            let label = labels.get(index).cloned().unwrap_or_else(|| {
                crate::settings_file::load_ansi_encoding_label(
                    path.unwrap_or(std::path::Path::new("")),
                )
            });
            bar.window()
                .set_ansi_encoding(i32::try_from(index).unwrap_or(0));
            if let Some(path) = path
                && let Err(error) = crate::settings_file::save_ansi_encoding_label(path, &label)
            {
                eprintln!("ANSI encoding was not saved to {}: {error}", path.display());
            }
            true
        }
        Command::AnsiInformation(index) => {
            let labels = crate::settings_file::ansi_encoding_menu_labels();
            let Some(label) = labels.get(index).map(String::as_str) else {
                return true;
            };
            let details = avro_config::ansi_mappings::describe_ansi_mapping(label, None);
            crate::external::notice(
                "ANSI Encoding",
                &details.unwrap_or_else(|| label.to_owned()),
            );
            true
        }
        Command::AnsiExport(index) => {
            let labels = crate::settings_file::ansi_encoding_menu_labels();
            let Some(label) = labels.get(index).cloned() else {
                return true;
            };
            let Some(dir) = avro_config::ansi_mappings::default_ansi_mappings_dir() else {
                crate::external::notice(
                    "Export Mapping",
                    "The ANSI mappings folder is not available on this system.",
                );
                return true;
            };
            let suggested = format!("{label}.json");
            let Some(chosen) = crate::file_dialog::save_ansi_mapping(Some(&dir), &suggested) else {
                return true;
            };
            match avro_config::ansi_mappings::export_ansi_mapping(&label, &chosen, None) {
                Ok(()) => crate::external::notice(
                    "Export Mapping",
                    &format!("The {label} mapping was exported to:\n{}", chosen.display()),
                ),
                Err(error) => crate::external::notice(
                    "Export Mapping",
                    &format!("The mapping could not be exported.\n\n{error}"),
                ),
            }
            true
        }
        Command::AnsiDelete(index) => {
            let labels = crate::settings_file::ansi_encoding_menu_labels();
            let Some(label) = labels.get(index).cloned() else {
                return true;
            };
            if !crate::external::confirm(
                "Delete Mapping",
                &format!("Are you sure you want to delete the mapping \"{label}\"?"),
            ) {
                return true;
            }
            match avro_config::ansi_mappings::remove_discovered_ansi_mapping(&label) {
                Ok(path) => {
                    refresh_bar_ansi_labels(bar);
                    crate::external::notice(
                        "Delete Mapping",
                        &format!("{} was deleted.", path.display()),
                    );
                }
                Err(error) => crate::external::notice(
                    "Delete Mapping",
                    &format!("The mapping could not be deleted.\n\n{error}"),
                ),
            }
            true
        }
        // Import is the shell's job: it needs the running bar to select the
        // new row and persist it (shell.rs `import_ansi_mapping`).
        Command::AnsiImport => false,
        Command::AnsiLocate => {
            if let Some(folder) = avro_config::ansi_mappings::default_ansi_mappings_dir() {
                let _ = std::fs::create_dir_all(&folder);
                if folder.is_dir() && crate::external::open_path(&folder) {
                    return true;
                }
            }
            crate::external::notice(
                "Locate Mapping",
                "The ANSI mappings folder could not be opened.",
            );
            true
        }
        _ => false,
    }
}

/// Re-reads the discovered ANSI encoding rows into the running bar after a
/// mapping file was deleted, clamping the selected row to the new list.
#[cfg(feature = "topbar")]
fn refresh_bar_ansi_labels(bar: &crate::topbar::AvroTopBarController) {
    let labels = crate::settings_file::ansi_encoding_menu_labels();
    let model: Vec<slint::SharedString> = labels
        .iter()
        .cloned()
        .map(slint::SharedString::from)
        .collect();
    bar.window()
        .set_ansi_encodings(slint::ModelRc::new(std::rc::Rc::new(
            slint::VecModel::from(model),
        )));
    let current = bar.window().get_ansi_encoding().max(0) as usize;
    if current >= labels.len() {
        bar.window().set_ansi_encoding(0);
    }
}

/// The dialog's 0-255 transparency level, rounded and clamped; the bar takes it
/// as the layered window's alpha byte directly, as the original does.
#[cfg_attr(not(any(feature = "topbar", test)), allow(dead_code))]
fn transparency_level(level: f32) -> i32 {
    level.round().clamp(0.0, 255.0) as i32
}

/// Pushes `options` into the running bar.
#[cfg(feature = "topbar")]
pub fn apply_to_bar(options: &AvroSettingsState, bar: &crate::topbar::AvroTopBarController) {
    let ui = bar.window();
    ui.set_output_unicode(!options.output_as_ansi);
    ui.set_ignore_capslock(options.ignore_caps_lock);
    ui.set_show_preview_window(options.show_preview_window);
    ui.set_suggestion_dictionary(options.phonetic_suggestion_mode == 0);
    ui.set_suggestion_character(options.phonetic_suggestion_mode == 1);
    ui.set_suggestion_classic(options.phonetic_suggestion_mode == 2);
    ui.set_tab_browses(options.use_tab_to_browse);
    ui.set_remember_hint(options.remember_choice);
    ui.set_pipe_key_dot(options.type_dot_with_pipe);
    ui.set_jo_nukta(options.type_jo_nukta_shift_j);
    ui.set_auto_correct(options.enable_auto_correct);
    ui.set_fixed_modern(options.fixed_typing_style == 0);
    ui.set_fixed_old(options.fixed_typing_style == 1);
    ui.set_old_style_reph(options.enable_old_style_reph);
    ui.set_auto_vowel(options.enable_auto_vowel_forming);
    ui.set_auto_fix_chandra(options.auto_fix_chandra_position);
    ui.set_bangla_number_pad(options.enable_bangla_in_numpad);

    ui.set_show_hotkeys_on_menu(options.show_hotkeys_on_menu);
    ui.set_hotkey_mode_switch(slint::SharedString::from(crate::hotkey::menu_shortcut(
        &options.hotkey_mode_switch,
    )));
    ui.set_hotkey_spell_checker(slint::SharedString::from(crate::hotkey::menu_shortcut(
        &options.hotkey_spell_checker,
    )));
    ui.set_hotkey_text_converter(slint::SharedString::from(crate::hotkey::menu_shortcut(
        &options.hotkey_text_converter,
    )));

    ui.set_semi_transparent(options.semi_transparent);
    ui.set_transparency_level(transparency_level(options.transparency_level));
    bar.set_close_button_mode(options.close_button_mode);
    bar.set_mode_scope(options.mode_switch_scope_idx);
    bar.refresh_transparency();
    crate::topbar_hotkeys::update_bindings(options);
}

/// Runs one global hotkey action against the bar. Returns true when the action
/// changed `options`, so the caller must save them and refresh the dialog.
#[cfg(feature = "topbar")]
pub fn run_hotkey_action(
    action: crate::topbar_hotkeys::HotkeyAction,
    bar: &crate::topbar::AvroTopBarController,
    options: &mut AvroSettingsState,
) -> bool {
    use crate::topbar_hotkeys::HotkeyAction;
    match action {
        HotkeyAction::ModeSwitch => {
            bar.toggle_mode();
            false
        }
        HotkeyAction::LayoutSwitch => {
            bar.cycle_layout();
            false
        }
        HotkeyAction::SpellChecker => {
            crate::external::launch_tool(TOOL_SPELL_CHECKER);
            false
        }
        HotkeyAction::TextConverter => {
            crate::external::launch_tool(TOOL_TEXT_CONVERTER);
            false
        }
        HotkeyAction::OutputToggle => {
            options.output_as_ansi = !options.output_as_ansi;
            bar.apply_options(options);
            true
        }
        HotkeyAction::UnicodeMode => {
            let mut state = bar.state();
            options.output_as_ansi = false;
            let is_bangla = state.toggle_unicode_mode();
            bar.set_state(state);
            bar.apply_options(options);
            avro_ipc::publish_keyboard_mode(is_bangla);
            true
        }
        HotkeyAction::AnsiMode => {
            let mut state = bar.state();
            options.output_as_ansi = true;
            let is_bangla = state.toggle_ansi_mode();
            bar.set_state(state);
            bar.apply_options(options);
            avro_ipc::publish_keyboard_mode(is_bangla);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Switch = (
        &'static str,
        fn(&AvroSettingsState, &AvroSettingsState) -> bool,
    );

    #[test]
    fn every_switch_in_the_tools_menu_changes_its_own_option() {
        let cases: &[Switch] = &[
            ("Show Preview Window", |a, b| {
                a.show_preview_window != b.show_preview_window
            }),
            ("Use Tab for suggestions", |a, b| {
                a.use_tab_to_browse != b.use_tab_to_browse
            }),
            ("Remember my choice", |a, b| {
                a.remember_choice != b.remember_choice
            }),
            ("Pipe key types Dot", |a, b| {
                a.type_dot_with_pipe != b.type_dot_with_pipe
            }),
            ("Jo+Nukta with Shift+J", |a, b| {
                a.type_jo_nukta_shift_j != b.type_jo_nukta_shift_j
            }),
            ("Enable Auto Correct", |a, b| {
                a.enable_auto_correct != b.enable_auto_correct
            }),
            ("Old Style Reph", |a, b| {
                a.enable_old_style_reph != b.enable_old_style_reph
            }),
            ("Automatic Vowel Forming", |a, b| {
                a.enable_auto_vowel_forming != b.enable_auto_vowel_forming
            }),
            ("Automatically fix Chandrabindu position", |a, b| {
                a.auto_fix_chandra_position != b.auto_fix_chandra_position
            }),
            ("Bangla in NumberPad", |a, b| {
                a.enable_bangla_in_numpad != b.enable_bangla_in_numpad
            }),
            ("Ignore Caps Lock for Bangla typing", |a, b| {
                a.ignore_caps_lock != b.ignore_caps_lock
            }),
        ];
        for (label, differs) in cases {
            let mut options = AvroSettingsState::default();
            let before = options.clone();
            assert_eq!(
                menu_command(label, &mut options),
                Command::Changed,
                "{label}"
            );
            assert!(differs(&options, &before), "{label} changed nothing");
        }
    }

    #[test]
    fn the_exclusive_choices_pick_one_side() {
        let mut options = AvroSettingsState::default();
        for (label, expected) in [
            ("Dictionary mode", 0),
            ("Character mode", 1),
            ("Classic phonetic", 2),
        ] {
            assert_eq!(menu_command(label, &mut options), Command::Changed);
            assert_eq!(options.phonetic_suggestion_mode, expected, "{label}");
        }
        for (label, expected) in [("Modern Style Typing", 0), ("Old Style Typing", 1)] {
            assert_eq!(menu_command(label, &mut options), Command::Changed);
            assert_eq!(options.fixed_typing_style, expected, "{label}");
        }
        for (label, expected) in [("Output as Unicode", false), ("Output as ANSI", true)] {
            assert_eq!(menu_command(label, &mut options), Command::Changed);
            assert_eq!(options.output_as_ansi, expected, "{label}");
        }
    }

    #[test]
    fn the_options_entries_open_their_own_page() {
        for (label, page) in [
            ("Options...", GENERAL),
            ("Avro Phonetic Options", PHONETIC),
            ("Edit/Import Auto Correct entries...", PHONETIC),
            ("Fixed Keyboard Layout Options", FIXED),
        ] {
            let mut options = AvroSettingsState::default();
            assert_eq!(
                menu_command(label, &mut options),
                Command::OpensSettings(page),
                "{label}"
            );
            assert_eq!(options, AvroSettingsState::default(), "{label}");
        }
    }

    #[test]
    fn web_entries_open_their_avro_addresses() {
        for (label, url) in [
            ("Check for Update", URL_UPDATE),
            ("Resources Management", URL_RESOURCES),
            ("Free Bangla Fonts...", URL_FONTS),
            ("www.OmicronLab.com", URL_OMICRONLAB),
            ("Avro Community on Telegram", URL_TELEGRAM),
            ("Avro Community on Facebook", URL_FACEBOOK),
        ] {
            let mut options = AvroSettingsState::default();
            assert_eq!(
                menu_command(label, &mut options),
                Command::OpenUrl(url),
                "{label}"
            );
            assert_eq!(options, AvroSettingsState::default(), "{label}");
        }
        assert!(URL_FONTS.contains("omicronlab.com/go.php?id=4"));
        assert!(URL_OMICRONLAB.contains("omicronlab.com/go.php?id=2"));
    }

    #[test]
    fn tool_entries_ask_the_shell_to_launch() {
        for (label, tool) in [
            ("Avro Text Converter", TOOL_TEXT_CONVERTER),
            ("Keyboard Layout Editor", TOOL_LAYOUT_EDITOR),
            ("Skin Designer", TOOL_SKIN_DESIGNER),
            ("Spell checker...", TOOL_SPELL_CHECKER),
        ] {
            let mut options = AvroSettingsState::default();
            assert_eq!(
                menu_command(label, &mut options),
                Command::Launch(tool),
                "{label}"
            );
        }
    }

    #[test]
    fn ansi_encoding_rows_and_mapping_actions_have_their_own_commands() {
        let mut options = AvroSettingsState::default();
        // The rows are whatever mapping files were discovered locally (or the
        // single compiled `Default` row on a clean machine).
        let labels = crate::settings_file::ansi_encoding_menu_labels();
        assert!(!labels.is_empty());
        for (index, label) in labels.iter().enumerate() {
            assert_eq!(
                menu_command(label, &mut options),
                Command::SetAnsiEncoding(index),
                "{label}"
            );
            assert_eq!(options.ansi_encoding, *label, "{label}");
            assert_eq!(
                menu_command(&format!("Information: {label}"), &mut options),
                Command::AnsiInformation(index),
                "{label}"
            );
            assert_eq!(
                menu_command(&format!("Export Mapping: {label}"), &mut options),
                Command::AnsiExport(index),
                "{label}"
            );
            assert_eq!(
                menu_command(&format!("Delete Mapping: {label}"), &mut options),
                Command::AnsiDelete(index),
                "{label}"
            );
        }
        assert_eq!(
            menu_command("Import Mapping...", &mut options),
            Command::AnsiImport
        );
        assert_eq!(
            menu_command("Locate Mapping...", &mut options),
            Command::AnsiLocate
        );
        assert_eq!(
            menu_command("Import Layout...", &mut options),
            Command::LayoutImport
        );
        assert_eq!(options.ansi_encoding, labels[labels.len() - 1]);
    }

    #[test]
    fn a_label_the_options_do_not_own_is_left_to_the_shell() {
        let mut options = AvroSettingsState::default();
        for label in ["About current keyboard layout...", "", "options..."] {
            assert_eq!(menu_command(label, &mut options), Command::Other, "{label}");
            assert_eq!(options, AvroSettingsState::default(), "{label}");
        }
    }

    #[test]
    fn the_table_has_no_duplicate_labels() {
        let labels = [
            "Options...",
            "Avro Phonetic Options",
            "Edit/Import Auto Correct entries...",
            "Fixed Keyboard Layout Options",
            "Show Preview Window",
            "Dictionary mode",
            "Character mode",
            "Classic phonetic",
            "Use Tab for suggestions",
            "Remember my choice",
            "Pipe key types Dot",
            "Jo+Nukta with Shift+J",
            "Enable Auto Correct",
            "Modern Style Typing",
            "Old Style Typing",
            "Old Style Reph",
            "Automatic Vowel Forming",
            "Automatically fix Chandrabindu position",
            "Bangla in NumberPad",
            "Output as Unicode",
            "Output as ANSI",
            "Ignore Caps Lock for Bangla typing",
            "Check for Update",
            "Resources Management",
            "Free Bangla Fonts...",
            "www.OmicronLab.com",
            "Avro Community on Telegram",
            "Avro Community on Facebook",
            "Avro Text Converter",
            "Keyboard Layout Editor",
            "Skin Designer",
            "Spell checker...",
            "Import Mapping...",
            "Locate Mapping...",
            "Import Layout...",
        ];
        let mut seen = labels.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), labels.len());
        let dynamic = crate::settings_file::ansi_encoding_menu_labels();
        for label in labels.into_iter().chain(dynamic.iter().map(String::as_str)) {
            let mut options = AvroSettingsState::default();
            assert_ne!(menu_command(label, &mut options), Command::Other, "{label}");
        }
    }

    #[test]
    fn transparency_is_the_dialogs_level_clamped_to_an_alpha_byte() {
        assert_eq!(transparency_level(0.0), 0);
        assert_eq!(transparency_level(80.0), 80);
        assert_eq!(transparency_level(180.4), 180);
        assert_eq!(transparency_level(255.0), 255);
        assert_eq!(transparency_level(300.0), 255);
        assert_eq!(transparency_level(-5.0), 0);
    }
}
