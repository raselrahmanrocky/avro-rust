//! The "Customize Avro Keyboard" dialog (`ui/settings_fluent_light.slint`) and
//! the 36 options it edits.
//!
//! [`crate::settings_file`] reads and writes the options as data. This module is
//! the bridge: [`apply`] copies an [`AvroSettingsState`] into the window,
//! [`collect`] copies the window back out, and [`run`] does both around the
//! window's own event loop.

// The generated window's properties are the `.slint` file's, not this crate's.
#![allow(missing_docs)]

// The build script writes this file and does not hand it to `include_modules!()`,
// because that macro reads `SLINT_INCLUDE_GENERATED`, which points at the Top
// Bar's output when both features are on.
include!(concat!(env!("OUT_DIR"), "/settings.rs"));

use std::path::Path;

use slint::{ComponentHandle as _, Global as _};

use crate::settings_file::{self, AvroSettingsState};

/// Copies `options` into the window, so every control shows them.
pub fn apply(ui: &SettingsWindow, options: &AvroSettingsState) {
    let settings = Settings::get(ui);
    settings.set_start_with_windows(options.start_with_windows);
    settings.set_show_splash_at_startup(options.show_splash_at_startup);
    settings.set_startup_run_mode(options.startup_run_mode);
    settings.set_auto_check_updates(options.auto_check_updates);
    settings.set_include_beta_updates(options.include_beta_updates);
    settings.set_close_button_mode(options.close_button_mode);
    settings.set_semi_transparent(options.semi_transparent);
    settings.set_transparency_level(options.transparency_level.round().clamp(0.0, 255.0) as i32);
    settings.set_selected_skin_idx(options.selected_skin_idx);
    settings.set_selected_theme_idx(options.selected_theme_idx);
    settings.set_hotkey_mode_switch(options.hotkey_mode_switch_idx);
    settings.set_hotkey_output_toggle(options.hotkey_output_toggle_idx);
    settings.set_hotkey_spell_checker(options.hotkey_spell_checker_idx);
    settings.set_hotkey_text_converter(options.hotkey_text_converter_idx);
    settings.set_hotkey_layout_switcher(options.hotkey_layout_switcher_idx);
    settings.set_auto_change_input_locale(options.auto_change_input_locale);
    settings.set_bangla_locale(options.bangla_locale);
    settings.set_show_preview_window(options.show_preview_window);
    settings.set_phonetic_suggestion_mode(options.phonetic_suggestion_mode);
    settings.set_use_tab_to_browse(options.use_tab_to_browse);
    settings.set_remember_choice(options.remember_choice);
    settings.set_enable_auto_correct(options.enable_auto_correct);
    settings.set_type_jo_nukta_shift_j(options.type_jo_nukta_shift_j);
    settings.set_type_dot_with_pipe(options.type_dot_with_pipe);
    settings.set_fixed_typing_style(options.fixed_typing_style);
    settings.set_enable_old_style_reph(options.enable_old_style_reph);
    settings.set_enable_auto_vowel_forming(options.enable_auto_vowel_forming);
    settings.set_auto_fix_chandra_position(options.auto_fix_chandra_position);
    settings.set_enable_bangla_in_numpad(options.enable_bangla_in_numpad);
    settings.set_output_as_ansi(options.output_as_ansi);
    settings.set_mode_switch_scope_idx(options.mode_switch_scope_idx);
    settings.set_show_hotkeys_on_menu(options.show_hotkeys_on_menu);
    settings.set_show_ansi_warning(options.show_ansi_warning);
    settings.set_enable_ctrl_alt_v_unicode(options.enable_ctrl_alt_v_unicode);
    settings.set_enable_ctrl_alt_b_ansi(options.enable_ctrl_alt_b_ansi);
    settings.set_ignore_caps_lock(options.ignore_caps_lock);
}

/// The options the window is currently showing.
#[must_use]
pub fn collect(ui: &SettingsWindow) -> AvroSettingsState {
    let settings = Settings::get(ui);
    AvroSettingsState {
        start_with_windows: settings.get_start_with_windows(),
        show_splash_at_startup: settings.get_show_splash_at_startup(),
        startup_run_mode: clamp_choice(settings.get_startup_run_mode(), 3),
        auto_check_updates: settings.get_auto_check_updates(),
        include_beta_updates: settings.get_include_beta_updates(),
        close_button_mode: clamp_choice(settings.get_close_button_mode(), 3),
        semi_transparent: settings.get_semi_transparent(),
        transparency_level: settings.get_transparency_level().clamp(0, 255) as f32,
        selected_skin_idx: clamp_choice(settings.get_selected_skin_idx(), 4),
        selected_theme_idx: clamp_choice(settings.get_selected_theme_idx(), 4),
        hotkey_mode_switch_idx: clamp_choice(settings.get_hotkey_mode_switch(), 3),
        hotkey_output_toggle_idx: clamp_choice(settings.get_hotkey_output_toggle(), 3),
        hotkey_spell_checker_idx: clamp_choice(settings.get_hotkey_spell_checker(), 3),
        hotkey_text_converter_idx: clamp_choice(settings.get_hotkey_text_converter(), 3),
        hotkey_layout_switcher_idx: clamp_choice(settings.get_hotkey_layout_switcher(), 3),
        auto_change_input_locale: settings.get_auto_change_input_locale(),
        bangla_locale: clamp_choice(settings.get_bangla_locale(), 3),
        show_preview_window: settings.get_show_preview_window(),
        phonetic_suggestion_mode: clamp_choice(settings.get_phonetic_suggestion_mode(), 3),
        use_tab_to_browse: settings.get_use_tab_to_browse(),
        remember_choice: settings.get_remember_choice(),
        enable_auto_correct: settings.get_enable_auto_correct(),
        type_jo_nukta_shift_j: settings.get_type_jo_nukta_shift_j(),
        type_dot_with_pipe: settings.get_type_dot_with_pipe(),
        fixed_typing_style: clamp_choice(settings.get_fixed_typing_style(), 2),
        enable_old_style_reph: settings.get_enable_old_style_reph(),
        enable_auto_vowel_forming: settings.get_enable_auto_vowel_forming(),
        auto_fix_chandra_position: settings.get_auto_fix_chandra_position(),
        enable_bangla_in_numpad: settings.get_enable_bangla_in_numpad(),
        output_as_ansi: settings.get_output_as_ansi(),
        mode_switch_scope_idx: clamp_choice(settings.get_mode_switch_scope_idx(), 2),
        show_hotkeys_on_menu: settings.get_show_hotkeys_on_menu(),
        show_ansi_warning: settings.get_show_ansi_warning(),
        enable_ctrl_alt_v_unicode: settings.get_enable_ctrl_alt_v_unicode(),
        enable_ctrl_alt_b_ansi: settings.get_enable_ctrl_alt_b_ansi(),
        ignore_caps_lock: settings.get_ignore_caps_lock(),
    }
}

fn clamp_choice(value: i32, count: i32) -> i32 {
    value.clamp(0, count - 1)
}

/// Loads the saved options into the window.
pub fn load(ui: &SettingsWindow, path: &Path) {
    apply(ui, &settings_file::load(path));
}

/// Writes the options the window is showing.
///
/// # Errors
///
/// [`std::io::Error`] when the settings file cannot be written.
pub fn save(ui: &SettingsWindow, path: &Path) -> std::io::Result<()> {
    settings_file::save(path, &collect(ui))
}

/// Makes Apply write the settings file and Cancel restore the saved options.
pub fn bind_settings_file(ui: &SettingsWindow, path: std::path::PathBuf) {
    bind_settings(ui, path, |_| {});
}

/// The same binding, with `on_applied` told what the user just applied.
pub fn bind_settings<F>(ui: &SettingsWindow, path: std::path::PathBuf, on_applied: F)
where
    F: Fn(AvroSettingsState) + 'static,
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
    let cancel_path = path.clone();
    ui.on_cancel_clicked(move || {
        if let Some(ui) = enabled.upgrade() {
            load(&ui, &cancel_path);
            let _ = ui.hide();
        }
    });

    let enabled = ui.as_weak();
    ui.on_ok_clicked(move || {
        if let Some(ui) = enabled.upgrade() {
            let _ = ui.hide();
        }
    });

    let enabled = ui.as_weak();
    ui.on_close_requested(move || {
        if let Some(ui) = enabled.upgrade() {
            let _ = ui.hide();
        }
    });
}

/// Opens the dialog, with the options the user saved last time.
///
/// # Errors
///
/// Fails when no windowing backend is compiled in or the window cannot be made.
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
    //! The bridge copies one field per option in two directions. Passing every
    //! option through a window and reading it back catches a missed direction.

    use std::rc::Rc;

    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, PlatformError, WindowAdapter};

    use super::*;
    use crate::settings_file::tests::everything_changed;

    struct Headless {
        window: Rc<MinimalSoftwareWindow>,
    }

    impl Platform for Headless {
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

        assert_eq!(
            collect(&ui),
            AvroSettingsState::default(),
            "the window's defaults and the documented defaults must match",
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
