//! The Top Bar's menus and the Settings dialog are two faces of one set of
//! options. [`menu_command`] maps a menu label to a change in
//! [`AvroSettingsState`]; [`apply_to_bar`] pushes that state into the bar.

use crate::settings_file::AvroSettingsState;

/// What a Top Bar menu entry asked the shell to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// An option changed.
    Changed,
    /// Open the Settings dialog on this page.
    OpensSettings(i32),
    /// Nothing to do with the options.
    Other,
}

/// The General page.
pub const GENERAL: i32 = 0;
/// The Avro Phonetic page.
pub const PHONETIC: i32 = 4;
/// The Fixed Layouts page.
pub const FIXED: i32 = 5;

/// Applies the menu entry `label` to `options`.
pub fn menu_command(label: &str, options: &mut AvroSettingsState) -> Command {
    match label {
        "Options..." => return Command::OpensSettings(GENERAL),
        "Avro Phonetic Options" => return Command::OpensSettings(PHONETIC),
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
        "Bangla in NumberPad" => {
            options.enable_bangla_in_numpad = !options.enable_bangla_in_numpad;
        }

        "Output as Unicode" => options.output_as_ansi = false,
        "Output as ANSI" => options.output_as_ansi = true,
        "Ignore CapsLock for Bangla typing" => {
            options.ignore_caps_lock = !options.ignore_caps_lock;
        }

        _ => return Command::Other,
    }
    Command::Changed
}

/// Converts a 0-255 dialog transparency to the Top Bar's 0-100 percent.
#[cfg_attr(not(feature = "topbar"), allow(dead_code))]
fn transparency_percent(level: f32) -> i32 {
    (level.clamp(0.0, 255.0) / 255.0 * 100.0).round() as i32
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
    ui.set_bangla_number_pad(options.enable_bangla_in_numpad);

    ui.set_semi_transparent(options.semi_transparent);
    ui.set_transparency_percent(transparency_percent(options.transparency_level));
    bar.refresh_transparency();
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
            ("Bangla in NumberPad", |a, b| {
                a.enable_bangla_in_numpad != b.enable_bangla_in_numpad
            }),
            ("Ignore CapsLock for Bangla typing", |a, b| {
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
    fn a_label_the_options_do_not_own_is_left_to_the_shell() {
        let mut options = AvroSettingsState::default();
        for label in [
            "About current keyboard layout...",
            "Avro Text Converter",
            "Check for Update",
            "Spell checker...",
            "",
            "options...",
        ] {
            assert_eq!(menu_command(label, &mut options), Command::Other, "{label}");
            assert_eq!(options, AvroSettingsState::default(), "{label}");
        }
    }

    #[test]
    fn the_table_has_no_duplicate_labels() {
        let labels = [
            "Options...",
            "Avro Phonetic Options",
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
            "Bangla in NumberPad",
            "Output as Unicode",
            "Output as ANSI",
            "Ignore CapsLock for Bangla typing",
        ];
        let mut seen = labels.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), labels.len());
        for label in labels {
            let mut options = AvroSettingsState::default();
            assert_ne!(menu_command(label, &mut options), Command::Other, "{label}");
        }
    }

    #[test]
    fn transparency_is_scaled_to_the_bars_percent() {
        assert_eq!(transparency_percent(0.0), 0);
        assert_eq!(transparency_percent(255.0), 100);
        assert_eq!(transparency_percent(80.0), 31);
    }
}
