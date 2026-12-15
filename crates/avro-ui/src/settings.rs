//! The "Customize Avro Keyboard" dialog (`ui/settings.slint`) and the options it
//! edits (R-D48, R-D49).
//!
//! The file is the design: every control is drawn by the `.slint` file itself
//! rather than taken from `std-widgets`, so the dialog is the original's own
//! Windows look and not the toolkit's. `ui/settings.slint` carries the measured
//! geometry and the palette it was decoded from.
//!
//! Three pieces, each with one job:
//!
//! * the `.slint` file draws the dialog and holds its options in the exported
//!   `Settings` global — the single source of truth for what a control shows;
//! * [`crate::settings_file`] reads and writes those options as data, with no
//!   Slint type in sight;
//! * this module is the bridge between the two: [`apply`] copies a
//!   [`DialogSettings`] into the window, [`collect`] copies the window back out,
//!   and [`run`] does both around the window's own event loop.
//!
//! ```text
//! cargo run -p avro-ui --features settings-shot --example settings_shot -- out.png
//! ```

// The generated window's properties are the `.slint` file's, not this crate's:
// documenting them here would duplicate the design and could drift from it.
#![allow(missing_docs)]

// The build script writes this file and does not hand it to
// `include_modules!()`, because that macro reads `SLINT_INCLUDE_GENERATED`,
// which points at the Top Bar's output when both features are on.
include!(concat!(env!("OUT_DIR"), "/settings.rs"));

use std::path::Path;

use slint::{ComponentHandle as _, Global as _, Model as _};

use crate::settings_file::{
    self, AppTheme, BanglaLocale, CloseButtonMode, DialogSettings, FixedTypingStyle,
    ModeSwitchScope, SuggestionMode, ThemeChoice,
};

/// Copies `options` into the window, so every control shows them.
pub fn apply(ui: &SettingsWindow, options: &DialogSettings) {
    let settings = Settings::get(ui);
    settings.set_start_with_windows(options.start_with_windows);
    settings.set_show_splash(options.show_splash);
    settings.set_startup_run_mode(options.startup_run_mode.index());
    settings.set_auto_check_updates(options.auto_check_updates);
    settings.set_include_prerelease(options.include_prerelease);
    settings.set_close_button_mode(options.close_button_mode.index());
    settings.set_semi_transparent(options.semi_transparent);
    settings.set_transparency_level(i32::from(options.transparency_level));
    settings.set_skin(index_of(&settings.get_skin_ids(), &options.skin));
    settings.set_theme(options.theme.index());
    settings.set_hotkey_mode_switch(index_of(
        &settings.get_hotkey_choices(),
        &options.hotkey_mode_switch,
    ));
    settings.set_hotkey_output_toggle(index_of(
        &settings.get_hotkey_choices(),
        &options.hotkey_output_toggle,
    ));
    settings.set_hotkey_spell_checker(index_of(
        &settings.get_hotkey_choices(),
        &options.hotkey_spell_checker,
    ));
    settings.set_hotkey_text_converter(index_of(
        &settings.get_hotkey_choices(),
        &options.hotkey_text_converter,
    ));
    settings.set_hotkey_layout_switcher(index_of(
        &settings.get_hotkey_choices(),
        &options.hotkey_layout_switcher,
    ));
    settings.set_locale_follows_mode(options.locale_follows_mode);
    settings.set_bangla_locale(options.bangla_locale.index());
    settings.set_show_preview_window(options.show_preview_window);
    settings.set_phonetic_suggestion_mode(options.phonetic_suggestion_mode.index());
    settings.set_tab_browses_suggestions(options.tab_browses_suggestions);
    settings.set_remember_hint_choice(options.remember_hint_choice);
    settings.set_auto_correct(options.auto_correct);
    settings.set_jo_nukta_shift_j(options.jo_nukta_shift_j);
    settings.set_dot_with_pipe_key(options.dot_with_pipe_key);
    settings.set_fixed_typing_style(options.fixed_typing_style.index());
    settings.set_old_style_reph(options.old_style_reph);
    settings.set_automatic_vowel_forming(options.automatic_vowel_forming);
    settings.set_fix_chandra(options.fix_chandra);
    settings.set_bangla_number_pad(options.bangla_number_pad);
    settings.set_output_as_ansi(options.output_as_ansi);
    settings.set_mode_switch_scope(options.mode_switch_scope.index());
    settings.set_show_hotkeys_on_menu(options.show_hotkeys_on_menu);
    settings.set_show_ansi_warning(options.show_ansi_warning);
    settings.set_ctrl_alt_v_unicode(options.ctrl_alt_v_unicode);
    settings.set_ctrl_alt_b_ansi(options.ctrl_alt_b_ansi);
    settings.set_ignore_caps_lock(options.ignore_caps_lock);
    settings.set_show_startup_wizard(options.show_startup_wizard);
    settings.set_app_theme(options.app_theme.index());
    settings.set_show_layout_switch_notification(options.show_layout_switch_notification);
    settings.set_show_ansi_switch_notification(options.show_ansi_switch_notification);
    settings.set_hotkey_ansi_version_switch(index_of(
        &settings.get_hotkey_choices(),
        &options.hotkey_ansi_version_switch,
    ));
    settings.set_follow_caret(options.follow_caret);
    settings.set_save_candidate(options.save_candidate);
    settings.set_add_to_phonetic_dict(options.add_to_phonetic_dict);
    settings.set_caret_sniffer(options.caret_sniffer);
    settings.set_ansi_version(index_of(
        &settings.get_ansi_versions(),
        &options.ansi_version,
    ));
    settings.set_unicode_toggle_shortcut(options.unicode_toggle_shortcut);
    settings.set_ansi_toggle_shortcut(options.ansi_toggle_shortcut);
    settings.set_default_layout(index_of(&settings.get_layouts(), &options.default_layout));
    settings.set_show_layout_on_top(options.show_layout_on_top);
    settings.set_layout_viewer_size(i32::from(options.layout_viewer_size));
    settings.set_tray_hint_show_times(i32::from(options.tray_hint_show_times));
    settings.set_top_hint_show_times(i32::from(options.top_hint_show_times));
    settings.set_snap_to_top(options.snap_to_top);
    settings.set_topbar_always_on_top(options.topbar_always_on_top);
}

/// The options the window is currently showing.
///
/// A radio button always carries a valid index, so the choices fall back to the
/// documented default only if a shell has set one out of range.
#[must_use]
pub fn collect(ui: &SettingsWindow) -> DialogSettings {
    let settings = Settings::get(ui);
    let defaults = DialogSettings::default();
    let level = settings.get_transparency_level().clamp(0, 100);
    DialogSettings {
        start_with_windows: settings.get_start_with_windows(),
        show_splash: settings.get_show_splash(),
        startup_run_mode: crate::settings_file::StartupRunMode::from_index(
            settings.get_startup_run_mode(),
        )
        .unwrap_or(defaults.startup_run_mode),
        auto_check_updates: settings.get_auto_check_updates(),
        include_prerelease: settings.get_include_prerelease(),
        close_button_mode: CloseButtonMode::from_index(settings.get_close_button_mode())
            .unwrap_or(defaults.close_button_mode),
        semi_transparent: settings.get_semi_transparent(),
        transparency_level: u8::try_from(level).unwrap_or(defaults.transparency_level),
        skin: choice_at(
            &settings.get_skin_ids(),
            settings.get_skin(),
            &defaults.skin,
        ),
        theme: ThemeChoice::from_index(settings.get_theme()).unwrap_or(defaults.theme),
        hotkey_mode_switch: choice_at(
            &settings.get_hotkey_choices(),
            settings.get_hotkey_mode_switch(),
            &defaults.hotkey_mode_switch,
        ),
        hotkey_output_toggle: choice_at(
            &settings.get_hotkey_choices(),
            settings.get_hotkey_output_toggle(),
            &defaults.hotkey_output_toggle,
        ),
        hotkey_spell_checker: choice_at(
            &settings.get_hotkey_choices(),
            settings.get_hotkey_spell_checker(),
            &defaults.hotkey_spell_checker,
        ),
        hotkey_text_converter: choice_at(
            &settings.get_hotkey_choices(),
            settings.get_hotkey_text_converter(),
            &defaults.hotkey_text_converter,
        ),
        hotkey_layout_switcher: choice_at(
            &settings.get_hotkey_choices(),
            settings.get_hotkey_layout_switcher(),
            &defaults.hotkey_layout_switcher,
        ),
        locale_follows_mode: settings.get_locale_follows_mode(),
        bangla_locale: BanglaLocale::from_index(settings.get_bangla_locale())
            .unwrap_or(defaults.bangla_locale),
        show_preview_window: settings.get_show_preview_window(),
        phonetic_suggestion_mode: SuggestionMode::from_index(
            settings.get_phonetic_suggestion_mode(),
        )
        .unwrap_or(defaults.phonetic_suggestion_mode),
        tab_browses_suggestions: settings.get_tab_browses_suggestions(),
        remember_hint_choice: settings.get_remember_hint_choice(),
        auto_correct: settings.get_auto_correct(),
        jo_nukta_shift_j: settings.get_jo_nukta_shift_j(),
        dot_with_pipe_key: settings.get_dot_with_pipe_key(),
        fixed_typing_style: FixedTypingStyle::from_index(settings.get_fixed_typing_style())
            .unwrap_or(defaults.fixed_typing_style),
        old_style_reph: settings.get_old_style_reph(),
        automatic_vowel_forming: settings.get_automatic_vowel_forming(),
        fix_chandra: settings.get_fix_chandra(),
        bangla_number_pad: settings.get_bangla_number_pad(),
        output_as_ansi: settings.get_output_as_ansi(),
        mode_switch_scope: ModeSwitchScope::from_index(settings.get_mode_switch_scope())
            .unwrap_or(defaults.mode_switch_scope),
        show_hotkeys_on_menu: settings.get_show_hotkeys_on_menu(),
        show_ansi_warning: settings.get_show_ansi_warning(),
        ctrl_alt_v_unicode: settings.get_ctrl_alt_v_unicode(),
        ctrl_alt_b_ansi: settings.get_ctrl_alt_b_ansi(),
        ignore_caps_lock: settings.get_ignore_caps_lock(),
        show_startup_wizard: settings.get_show_startup_wizard(),
        app_theme: AppTheme::from_index(settings.get_app_theme()).unwrap_or(defaults.app_theme),
        show_layout_switch_notification: settings.get_show_layout_switch_notification(),
        show_ansi_switch_notification: settings.get_show_ansi_switch_notification(),
        hotkey_ansi_version_switch: choice_at(
            &settings.get_hotkey_choices(),
            settings.get_hotkey_ansi_version_switch(),
            &defaults.hotkey_ansi_version_switch,
        ),
        follow_caret: settings.get_follow_caret(),
        save_candidate: settings.get_save_candidate(),
        add_to_phonetic_dict: settings.get_add_to_phonetic_dict(),
        caret_sniffer: settings.get_caret_sniffer(),
        ansi_version: choice_at(
            &settings.get_ansi_versions(),
            settings.get_ansi_version(),
            &defaults.ansi_version,
        ),
        unicode_toggle_shortcut: settings.get_unicode_toggle_shortcut(),
        ansi_toggle_shortcut: settings.get_ansi_toggle_shortcut(),
        default_layout: choice_at(
            &settings.get_layouts(),
            settings.get_default_layout(),
            &defaults.default_layout,
        ),
        show_layout_on_top: settings.get_show_layout_on_top(),
        layout_viewer_size: u8::try_from(settings.get_layout_viewer_size().clamp(25, 200))
            .unwrap_or(defaults.layout_viewer_size),
        tray_hint_show_times: u8::try_from(settings.get_tray_hint_show_times().clamp(0, 10))
            .unwrap_or(defaults.tray_hint_show_times),
        top_hint_show_times: u8::try_from(settings.get_top_hint_show_times().clamp(0, 10))
            .unwrap_or(defaults.top_hint_show_times),
        snap_to_top: settings.get_snap_to_top(),
        topbar_always_on_top: settings.get_topbar_always_on_top(),
    }
}

/// The index of `value` in a list the `.slint` file owns, or `0` when it names
/// nothing there — an id from a newer version, or a hand-edited file.
fn index_of(items: &slint::ModelRc<slint::SharedString>, value: &str) -> i32 {
    (0..items.row_count())
        .find(|index| items.row_data(*index).is_some_and(|item| item == value))
        .and_then(|index| i32::try_from(index).ok())
        .unwrap_or_default()
}

/// The entry at `index` of a list the `.slint` file owns, or `fallback` when the
/// index is past its end.
fn choice_at(items: &slint::ModelRc<slint::SharedString>, index: i32, fallback: &str) -> String {
    usize::try_from(index)
        .ok()
        .and_then(|index| items.row_data(index))
        .map_or_else(|| String::from(fallback), |item| item.to_string())
}

/// Loads the saved options into the window.
///
/// A missing or damaged settings file costs the remembered options, never the
/// dialog: every field falls back to its documented default.
pub fn load(ui: &SettingsWindow, path: &Path) {
    apply(ui, &settings_file::load(path));
}

/// Writes the options the window is showing.
///
/// # Errors
///
/// [`std::io::Error`] when the settings file cannot be written; the dialog keeps
/// showing the options either way, and a shell that cannot save should say so.
pub fn save(ui: &SettingsWindow, path: &Path) -> std::io::Result<()> {
    settings_file::save(path, &collect(ui))
}

/// Makes **Apply** write the settings file and **Cancel** and the close button
/// put the saved options back, with nothing else to do afterwards.
pub fn bind_settings_file(ui: &SettingsWindow, path: std::path::PathBuf) {
    bind_settings(ui, path, |_| {});
}

/// The same binding, with `on_applied` told what the user just applied.
///
/// A shell that owns a running Top Bar uses this and not
/// [`bind_settings_file`]: the dialog writes the file, and the callback is where
/// the bar is brought up to date (R-D50). Slint holds one handler per callback,
/// so the two functions cannot be used together on one window.
pub fn bind_settings<F>(ui: &SettingsWindow, path: std::path::PathBuf, on_applied: F)
where
    F: Fn(DialogSettings) + 'static,
{
    let enabled = ui.as_weak();
    let apply_path = path.clone();
    ui.on_apply_settings(move || {
        if let Some(ui) = enabled.upgrade() {
            let options = collect(&ui);
            if let Err(error) = settings_file::save(&apply_path, &options) {
                eprintln!(
                    "Settings were not saved to {}: {error}",
                    apply_path.display()
                );
            }
            on_applied(options);
        }
    });

    let enabled = ui.as_weak();
    ui.on_cancel_dialog(move || {
        if let Some(ui) = enabled.upgrade() {
            load(&ui, &path);
        }
    });
}

/// Fills the Interface page's skin combo from the skins that are installed.
///
/// The id is the one a skin is discovered by (`skin::discover`), so choosing a
/// skin here and choosing it in the Top Bar's picker name the same entry, and
/// the dialog's choice is applied with the picker's own `set_skin` (R-D50).
/// The first entry is always the bar's built-in artwork, which is not a file.
pub fn set_skin_choices(ui: &SettingsWindow, choices: &[(String, String)]) {
    let settings = Settings::get(ui);
    let ids: Vec<slint::SharedString> = choices
        .iter()
        .map(|(id, _)| slint::SharedString::from(id.as_str()))
        .collect();
    let labels: Vec<slint::SharedString> = choices
        .iter()
        .map(|(_, label)| slint::SharedString::from(label.as_str()))
        .collect();
    settings.set_skin_ids(slint::ModelRc::new(slint::VecModel::from(ids)));
    settings.set_skin_labels(slint::ModelRc::new(slint::VecModel::from(labels)));
}

/// How many skins the Interface page is offering.
///
/// The number is read back rather than assumed, so a shell that filled the list
/// and a test that checks it agree on what the combo holds.
#[must_use]
pub fn skin_choice_count(ui: &SettingsWindow) -> usize {
    let settings = Settings::get(ui);
    let ids = settings.get_skin_ids();
    let labels = settings.get_skin_labels();
    // The two lists are filled together; the shorter one is what the combo can
    // actually show, which is the number that matters.
    ids.row_count().min(labels.row_count())
}

/// Fills the Global output page's ANSI encoding combo from the encodings that
/// are installed.
///
/// The ANSI encodings are data files, not an enum, so the list has to be built
/// from the directory the original keeps them in
/// (`docs/REVERSE_ENGINEERING.md` §2): [`settings_file::ansi_version_ids`]
/// reads one and returns the id the file stores plus the label the combo shows.
/// The id is what survives a save, so a reordering of the directory cannot
/// change what a saved setting means.
///
/// An empty list is ignored rather than applied: the `.slint` file's own
/// default (`v5` and its label) is then what the dialog offers, which is the
/// documented fallback for a machine with no encodings installed.
pub fn set_ansi_versions(ui: &SettingsWindow, choices: &[(String, String)]) {
    if choices.is_empty() {
        return;
    }
    let settings = Settings::get(ui);
    let ids: Vec<slint::SharedString> = choices
        .iter()
        .map(|(id, _)| slint::SharedString::from(id.as_str()))
        .collect();
    let labels: Vec<slint::SharedString> = choices
        .iter()
        .map(|(_, label)| slint::SharedString::from(label.as_str()))
        .collect();
    settings.set_ansi_versions(slint::ModelRc::new(slint::VecModel::from(ids)));
    settings.set_ansi_version_labels(slint::ModelRc::new(slint::VecModel::from(labels)));
}

/// Fills the Locale/Language page's default-layout combo.
///
/// The layouts are `Keyboard Layouts\*.avrolayout` files the original keeps on
/// disk (`docs/REVERSE_ENGINEERING.md` §3a), and the settings file stores the
/// **label** because that is what the original's `DefaultLayout` names. The
/// first entry is what the dialog shows when nothing else is known, so an empty
/// list leaves the `.slint` file's own default alone.
pub fn set_layout_choices(ui: &SettingsWindow, layouts: &[String]) {
    if layouts.is_empty() {
        return;
    }
    let items: Vec<slint::SharedString> = layouts
        .iter()
        .map(|layout| slint::SharedString::from(layout.as_str()))
        .collect();
    Settings::get(ui).set_layouts(slint::ModelRc::new(slint::VecModel::from(items)));
}

/// Opens the dialog, with the options the user saved last time.
///
/// The callbacks the shell has to answer — [`SettingsWindow::on_apply_settings`],
/// [`SettingsWindow::on_cancel_dialog`] and [`SettingsWindow::on_open_help`] —
/// are the `.slint` file's own. This function answers the first two from the
/// settings file, so bind [`SettingsWindow::on_open_help`] before calling it.
///
/// # Errors
///
/// Fails when no windowing backend is compiled in or the platform window cannot
/// be created, which is `run()`'s answer and not this function's.
pub fn run() -> Result<(), slint::PlatformError> {
    let ui = SettingsWindow::new()?;
    if let Some(path) = settings_file::settings_path() {
        load(&ui, &path);
        bind_settings_file(&ui, path);
    }
    ui.run()
}

#[cfg(all(test, feature = "settings-shot"))]
mod tests {
    //! The bridge copies one field per option in two directions, so its only
    //! possible failure is a field copied one way and not the other — and no
    //! amount of looking at the two functions finds that as reliably as passing
    //! values through a window and reading them back.
    //!
    //! The test needs a platform but no display: the `Settings` global is plain
    //! state, and `renderer-software` (which `settings-shot` turns on) supplies
    //! a window adapter that never has to draw.

    use std::rc::Rc;

    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, PlatformError, WindowAdapter};

    use super::*;
    use crate::settings_file::tests::everything_changed;

    /// A platform whose only window is never drawn into.
    struct Headless {
        /// The adapter every component is created on.
        window: Rc<MinimalSoftwareWindow>,
    }

    impl Platform for Headless {
        /// Hands the component the one window this test made.
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(self.window.clone())
        }
    }

    #[test]
    fn every_option_survives_a_trip_through_the_window() {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless { window }))
            .expect("this is the only test in this binary that installs a platform");
        let ui = SettingsWindow::new().expect("a window with no platform to size it");

        // Nothing has been loaded yet, so this is the `.slint` file's own
        // defaults read back through the bridge. They have to be
        // `DialogSettings::default()` field for field: a fresh window is what a
        // user with no settings file sees, and the first Apply would otherwise
        // silently change an option they never touched.
        assert_eq!(
            collect(&ui),
            DialogSettings::default(),
            "the window's defaults and the documented defaults must be one answer",
        );

        // Two lists the dialog can only show what a shell hands it: the ANSI
        // encodings (data files, not an enum) and the layouts (also files).
        // Filled with the values `everything_changed` names, so a field the
        // bridge forgets is a difference rather than a coincidence.
        set_ansi_versions(
            &ui,
            &[
                (
                    String::from("v5"),
                    String::from("V5 (SRV & Samit & TopType)"),
                ),
                (
                    String::from("v7"),
                    String::from("V7 (AdarshaLipi-Proshika)"),
                ),
            ],
        );
        set_layout_choices(
            &ui,
            &[
                String::from("Avro Phonetic (English to Bangla)"),
                String::from("Bijoy Layout"),
            ],
        );

        let options = everything_changed();
        apply(&ui, &options);
        assert_eq!(
            collect(&ui),
            options,
            "a field copied into the window but not out of it, or the reverse",
        );
    }
}
