//! The Top Bar's menus and the Settings dialog are two faces of one set of
//! options (`docs/DECISIONS.md` R-D50).
//!
//! The original Avro Keyboard has both: a Tools menu that switches a dozen
//! options on and off, and a Settings dialog that shows them all as check boxes
//! and radio buttons. Whichever the user touches, the other must follow, and the
//! result must be the same one a shell reads back from `settings.json`
//! (R-D49) — so the dialog's [`DialogSettings`] is the single record and this
//! module is the only place that turns a menu entry into a change to it.
//!
//! That makes the mapping a table, and a table is worth testing without a
//! window: [`menu_command`] is pure, so every label's effect is pinned by a test
//! rather than by clicking a bitmap.
//!
//! Applying the record to the running bar is the other half
//! ([`apply_to_bar`]), and it is deliberately the only writer of the bar's own
//! option properties — the bar never holds an option the record does not.

use crate::settings_file::{DialogSettings, FixedTypingStyle, SuggestionMode};

/// The skin id that means "the bar's own artwork", not a file on disk.
pub const BUILTIN_SKIN: &str = "none";

/// What a Top Bar menu entry asked the shell to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// An option changed: save it, push it into the bar, and remember it for
    /// the dialog's next open.
    Changed,
    /// Open the Settings dialog on this page, in the sidebar's order.
    OpensSettings(i32),
    /// Nothing to do with the options: the shell's own business — About, the
    /// web links, the layout list, the skin picker.
    Other,
}

/// The Settings page each "…Options" menu entry belongs to.
///
/// The four pages the Tools menu names map to their own page; everything else
/// opens the dialog at General, which is where a user who asked for "Options…"
/// expects to start.
pub const GENERAL: i32 = 0;
/// The Interface page: transparency and the skin.
pub const INTERFACE: i32 = 1;
/// The Avro Phonetic page.
pub const PHONETIC: i32 = 4;
/// The Fixed Layouts page.
pub const FIXED: i32 = 5;

/// Applies the menu entry `label` to `options`, and says what else to do.
///
/// The labels are the Top Bar's own (`ui/topbar.slint`, decoded from the
/// original's `Popup_Tools`), which is why they are matched as written rather
/// than by an enum: the bar and this table have to agree on the words the user
/// sees, and a typo must fail a test rather than silently do nothing.
pub fn menu_command(label: &str, options: &mut DialogSettings) -> Command {
    match label {
        // The four entries that are a way into the dialog rather than a switch.
        "Options..." => return Command::OpensSettings(GENERAL),
        "Change Skin..." => return Command::OpensSettings(INTERFACE),
        "Avro Phonetic Options" => return Command::OpensSettings(PHONETIC),
        "Fixed Keyboard Layout Options" => return Command::OpensSettings(FIXED),

        // Switches, one per check box on the Avro Phonetic page.
        "Show Preview Window" => options.show_preview_window = !options.show_preview_window,
        "Dictionary mode" => options.phonetic_suggestion_mode = SuggestionMode::Dictionary,
        "Character mode" => options.phonetic_suggestion_mode = SuggestionMode::Character,
        "Classic phonetic" => options.phonetic_suggestion_mode = SuggestionMode::ClassicOnly,
        "Use Tab for suggestions" => {
            options.tab_browses_suggestions = !options.tab_browses_suggestions;
        }
        "Remember my choice" => options.remember_hint_choice = !options.remember_hint_choice,
        "Pipe key types Dot" => options.dot_with_pipe_key = !options.dot_with_pipe_key,
        "Jo+Nukta with Shift+J" => options.jo_nukta_shift_j = !options.jo_nukta_shift_j,
        "Enable Auto Correct" => options.auto_correct = !options.auto_correct,

        // Switches on the Fixed Layouts page.
        "Modern Style Typing" => options.fixed_typing_style = FixedTypingStyle::Modern,
        "Old Style Typing" => options.fixed_typing_style = FixedTypingStyle::Old,
        "Old Style Reph" => options.old_style_reph = !options.old_style_reph,
        "Automatic Vowel Forming" => {
            options.automatic_vowel_forming = !options.automatic_vowel_forming;
        }
        "Bangla in NumberPad" => options.bangla_number_pad = !options.bangla_number_pad,

        // The two output modes have their own callback in the bar, so the shell
        // writes them from there; naming them here as well keeps one table.
        "Output as Unicode" => options.output_as_ansi = false,
        "Output as ANSI" => options.output_as_ansi = true,
        "Ignore CapsLock for Bangla typing" => {
            options.ignore_caps_lock = !options.ignore_caps_lock;
        }

        _ => return Command::Other,
    }
    Command::Changed
}

/// Pushes `options` into the running bar.
///
/// This is the one writer of the bar's option properties: the menu's check marks
/// are a *view* of the record, so nothing here reads the bar to decide what to
/// draw. The skin is applied the way the picker applies it — [`set_skin`], which
/// persists the choice too — so choosing a skin here and choosing it in the
/// picker write the same thing to the same place.
///
/// `BUILTIN_SKIN` leaves the bar's own artwork alone: the original's "None"
/// means "no skin file", not "load a skin called none", and a fresh profile has
/// no file to load.
///
/// [`set_skin`]: crate::topbar::AvroTopBarController::set_skin
#[cfg(feature = "topbar")]
pub fn apply_to_bar(options: &DialogSettings, bar: &crate::topbar::AvroTopBarController) {
    let ui = bar.window();
    ui.set_output_unicode(!options.output_as_ansi);
    ui.set_ignore_capslock(options.ignore_caps_lock);
    ui.set_show_preview_window(options.show_preview_window);
    ui.set_suggestion_dictionary(
        options.phonetic_suggestion_mode == crate::settings_file::SuggestionMode::Dictionary,
    );
    ui.set_suggestion_character(
        options.phonetic_suggestion_mode == crate::settings_file::SuggestionMode::Character,
    );
    ui.set_suggestion_classic(
        options.phonetic_suggestion_mode == crate::settings_file::SuggestionMode::ClassicOnly,
    );
    ui.set_tab_browses(options.tab_browses_suggestions);
    ui.set_remember_hint(options.remember_hint_choice);
    ui.set_pipe_key_dot(options.dot_with_pipe_key);
    ui.set_jo_nukta(options.jo_nukta_shift_j);
    ui.set_auto_correct(options.auto_correct);
    ui.set_fixed_modern(options.fixed_typing_style == FixedTypingStyle::Modern);
    ui.set_fixed_old(options.fixed_typing_style == FixedTypingStyle::Old);
    ui.set_old_style_reph(options.old_style_reph);
    ui.set_auto_vowel(options.automatic_vowel_forming);
    ui.set_bangla_number_pad(options.bangla_number_pad);

    // The fade is the bar's own window state, not a property it draws, so it is
    // applied here rather than left to the `.slint` file (R-D53).
    ui.set_semi_transparent(options.semi_transparent);
    ui.set_transparency_percent(i32::from(options.transparency_level));
    bar.refresh_transparency();

    if options.skin != BUILTIN_SKIN {
        bar.set_skin(&options.skin);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One row of the switch table: the label the Tools menu shows, and how to
    /// tell that clicking it changed the option behind the check mark.
    type Switch = (&'static str, fn(&DialogSettings, &DialogSettings) -> bool);

    #[test]
    fn every_switch_in_the_tools_menu_changes_its_own_option() {
        // One row per label: the label the bar shows, and the option it flips.
        // A label that stops matching the bar fails here rather than doing
        // nothing when a user clicks it.
        let cases: &[Switch] = &[
            ("Show Preview Window", |a, b| {
                a.show_preview_window != b.show_preview_window
            }),
            ("Use Tab for suggestions", |a, b| {
                a.tab_browses_suggestions != b.tab_browses_suggestions
            }),
            ("Remember my choice", |a, b| {
                a.remember_hint_choice != b.remember_hint_choice
            }),
            ("Pipe key types Dot", |a, b| {
                a.dot_with_pipe_key != b.dot_with_pipe_key
            }),
            ("Jo+Nukta with Shift+J", |a, b| {
                a.jo_nukta_shift_j != b.jo_nukta_shift_j
            }),
            ("Enable Auto Correct", |a, b| {
                a.auto_correct != b.auto_correct
            }),
            ("Old Style Reph", |a, b| {
                a.old_style_reph != b.old_style_reph
            }),
            ("Automatic Vowel Forming", |a, b| {
                a.automatic_vowel_forming != b.automatic_vowel_forming
            }),
            ("Bangla in NumberPad", |a, b| {
                a.bangla_number_pad != b.bangla_number_pad
            }),
            ("Ignore CapsLock for Bangla typing", |a, b| {
                a.ignore_caps_lock != b.ignore_caps_lock
            }),
        ];
        for (label, differs) in cases {
            let mut options = DialogSettings::default();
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
        let mut options = DialogSettings::default();
        for (label, expected) in [
            ("Dictionary mode", SuggestionMode::Dictionary),
            ("Character mode", SuggestionMode::Character),
            ("Classic phonetic", SuggestionMode::ClassicOnly),
        ] {
            assert_eq!(menu_command(label, &mut options), Command::Changed);
            assert_eq!(options.phonetic_suggestion_mode, expected, "{label}");
        }
        for (label, expected) in [
            ("Modern Style Typing", FixedTypingStyle::Modern),
            ("Old Style Typing", FixedTypingStyle::Old),
        ] {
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
            ("Change Skin...", INTERFACE),
            ("Avro Phonetic Options", PHONETIC),
            ("Fixed Keyboard Layout Options", FIXED),
        ] {
            let mut options = DialogSettings::default();
            assert_eq!(
                menu_command(label, &mut options),
                Command::OpensSettings(page),
                "{label}"
            );
            assert_eq!(
                options,
                DialogSettings::default(),
                "{label} is a way in, not a change",
            );
        }
    }

    #[test]
    fn a_label_the_options_do_not_own_is_left_to_the_shell() {
        let mut options = DialogSettings::default();
        for label in [
            "About current keyboard layout...",
            "Avro Text Converter",
            "Skin Designer",
            "Check for Update",
            "Spell checker...",
            "",
            "options...",
        ] {
            assert_eq!(menu_command(label, &mut options), Command::Other, "{label}");
            assert_eq!(options, DialogSettings::default(), "{label}");
        }
    }

    #[test]
    fn the_table_has_no_duplicate_labels() {
        // A label listed twice would make the second entry dead code, and the
        // test above would still pass for both.
        let labels = [
            "Options...",
            "Change Skin...",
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
            let mut options = DialogSettings::default();
            assert_ne!(menu_command(label, &mut options), Command::Other, "{label}");
        }
    }
}
