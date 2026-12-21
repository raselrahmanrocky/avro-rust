//! A running Top Bar with the Options dialog attached.
//!
//! The dialog owns the options, the bar is a view of them, and the Tools menu is
//! a second way to change them. Nothing polls: Apply writes the file and pushes
//! the state into the bar, and a Tools menu switch changes the same state. The
//! global hotkeys change the same record through one small action handler.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::ComponentHandle as _;

use crate::settings::{self, SettingsWindow};
use crate::settings_file::{self, AvroSettingsState};
use crate::shell_options::{self, Command};
use crate::topbar::AvroTopBarController;
use crate::topbar_hotkeys;

/// Creates the dialog, loads the options into it and into the bar, wires the
/// menu, the dialog links and the global hotkeys to it.
///
/// # Errors
///
/// When the dialog cannot be created.
pub fn attach(
    controller: &Rc<AvroTopBarController>,
    path: Option<PathBuf>,
) -> Result<SettingsWindow, slint::PlatformError> {
    attach_inner(controller, path, true)
}

/// The same binding, with `desktop` false for a headless test so it never
/// writes the Windows `Run` entry.
fn attach_inner(
    controller: &Rc<AvroTopBarController>,
    path: Option<PathBuf>,
    desktop: bool,
) -> Result<SettingsWindow, slint::PlatformError> {
    let dialog = SettingsWindow::new()?;
    dialog.set_native_chrome(true);
    if let Some(path) = &path {
        settings::load(&dialog, path);
    }
    controller.apply_options(&settings::collect(&dialog));
    if let Some(path) = &path {
        let encoding = settings_file::load_ansi_encoding(path);
        controller
            .window()
            .set_ansi_encoding(i32::try_from(encoding).unwrap_or(0));
    }

    let bar = Rc::clone(controller);
    let apply_dialog = dialog.as_weak();
    let apply_path = path.clone();
    settings::bind_settings(&dialog, path.clone(), move |mut options| {
        // Switching from Unicode to ANSI asks first when the warning is on.
        if bar.window().get_output_unicode()
            && options.output_as_ansi
            && !shell_options::confirm_ansi_switch(&options)
        {
            options.output_as_ansi = false;
            if let Some(ui) = apply_dialog.upgrade() {
                settings::apply(&ui, &options);
                save(apply_path.as_deref(), &options);
            }
        }
        if desktop {
            crate::system_settings::apply(&options);
        }
        bar.apply_options(&options);
    });

    let enabled = dialog.as_weak();
    let bar = Rc::clone(controller);
    let menu_path = path.clone();
    controller.bind_menu_commands(move |label| {
        let Some(ui) = enabled.upgrade() else {
            return;
        };
        let mut options = settings::collect(&ui);
        let was_ansi = options.output_as_ansi;
        match shell_options::menu_command(&label, &mut options) {
            Command::OpensSettings(page) => {
                ui.set_active_tab(page);
                let _ = settings::show(&ui);
            }
            Command::Changed => {
                if !was_ansi
                    && options.output_as_ansi
                    && !shell_options::confirm_ansi_switch(&options)
                {
                    options.output_as_ansi = false;
                }
                settings::apply(&ui, &options);
                bar.apply_options(&options);
                save(menu_path.as_deref(), &options);
            }
            command => {
                if !shell_options::run_common_command(command, &bar, menu_path.as_deref()) {
                    println!("Menu => {label}");
                }
            }
        }
    });

    let context_dialog = dialog.as_weak();
    let context_bar = Rc::clone(controller);
    let context_path = path.clone();
    controller.window().on_context_command(move |action, target, kind| {
        let Some(ui) = context_dialog.upgrade() else {
            return;
        };
        let command = shell_options::context_command(action.as_str(), target.as_str(), kind.as_str());
        match command {
            Command::OpensSettings(page) => {
                ui.set_active_tab(page);
                let _ = settings::show(&ui);
            }
            command => {
                if !shell_options::run_common_command(command, &context_bar, context_path.as_deref()) {
                    match action.as_str() {
                        "Edit" => crate::external::notice(
                            "Edit",
                            &format!("\"{target}\" cannot be edited in this build."),
                        ),
                        "Export" => crate::external::notice(
                            "Export",
                            &format!("Exporting \"{target}\" is not included in this build."),
                        ),
                        "Read Description" => crate::external::notice(
                            "Read Description",
                            &format!(
                                "{target}\n\n{}",
                                if kind.as_str() == "layout" {
                                    "A compiled-in keyboard layout."
                                } else {
                                    "A Top Bar setting."
                                }
                            ),
                        ),
                        "Delete" => crate::external::notice(
                            "Delete",
                            &format!("Deleting \"{target}\" is not included in this build."),
                        ),
                        _ => println!("Context => {action}: {target}"),
                    }
                }
            }
        }
    });

    bind_global_hotkeys(controller, &dialog, path);

    Ok(dialog)
}

/// Connects the Options dialog's capture state and the running bar to the
/// global keyboard hook.
///
/// The hook pauses while a hotkey field is recording so the key combination
/// reaches the dialog instead of firing the old action.
fn bind_global_hotkeys(
    controller: &Rc<AvroTopBarController>,
    dialog: &SettingsWindow,
    path: Option<PathBuf>,
) {
    let weak_dialog = dialog.as_weak();
    let weak_bar = Rc::downgrade(controller);
    let hotkey_path = path;
    let _ = topbar_hotkeys::install(move |action| {
        let (Some(bar), Some(ui)) = (weak_bar.upgrade(), weak_dialog.upgrade()) else {
            return;
        };
        let before = settings::collect(&ui);
        let mut options = before.clone();
        if shell_options::run_hotkey_action(action, &bar, &mut options) {
            if !before.output_as_ansi
                && options.output_as_ansi
                && !shell_options::confirm_ansi_switch(&options)
            {
                options.output_as_ansi = false;
                bar.apply_options(&options);
            }
            settings::apply(&ui, &options);
            save(hotkey_path.as_deref(), &options);
        }
    });
}

/// Prints what the bar reports, and writes the two events that are options.
pub fn bind_session(
    controller: &Rc<AvroTopBarController>,
    dialog: &SettingsWindow,
    path: Option<PathBuf>,
) {
    let mode_dialog = dialog.as_weak();
    let enabled = dialog.as_weak();
    let output_bar = Rc::clone(controller);
    controller.bind_session_callbacks(
        move |is_bangla| {
            println!("Mode => {}", if is_bangla { "Bangla" } else { "English" });
            if let Some(ui) = mode_dialog.upgrade() {
                let options = settings::collect(&ui);
                let _ = crate::system_settings::switch_input_locale(
                    options.auto_change_input_locale,
                    options.bangla_locale,
                    is_bangla,
                );
            }
        },
        |layout| println!("Layout => {layout}"),
        {
            let enabled = enabled.clone();
            let path = path.clone();
            move |unicode| {
                println!("Output => {}", if unicode { "Unicode" } else { "ANSI" });
                let Some(ui) = enabled.upgrade() else {
                    return;
                };
                let mut options = settings::collect(&ui);
                let was_ansi = options.output_as_ansi;
                if !unicode
                    && !was_ansi
                    && !shell_options::confirm_ansi_switch(&options)
                {
                    // Declined: put the bar's checkbox and state back.
                    output_bar.apply_options(&options);
                    return;
                }
                options.output_as_ansi = !unicode;
                settings::apply(&ui, &options);
                save(path.as_deref(), &options);
            }
        },
        {
            let path = path.clone();
            move |ignore_caps| {
                println!("Ignore CapsLock => {ignore_caps}");
                let Some(ui) = enabled.upgrade() else {
                    return;
                };
                let mut options = settings::collect(&ui);
                options.ignore_caps_lock = ignore_caps;
                settings::apply(&ui, &options);
                save(path.as_deref(), &options);
            }
        },
    );
}

/// Writes the state, saying so when it cannot.
fn save(path: Option<&Path>, options: &AvroSettingsState) {
    let Some(path) = path else {
        return;
    };
    if let Err(error) = crate::settings_file::save(path, options) {
        eprintln!("Settings were not saved to {}: {error}", path.display());
    }
}

#[cfg(all(test, feature = "settings-shot"))]
mod tests {
    use std::rc::Rc;

    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, PlatformError, WindowAdapter};

    use super::*;
    use crate::settings_file;

    struct Headless {
        window: Rc<MinimalSoftwareWindow>,
    }

    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(self.window.clone())
        }
    }

    #[test]
    fn the_menu_and_the_dialog_change_one_record_and_the_bar_follows() {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless { window }))
            .expect("the only test in this binary that installs a platform");

        let dir = std::env::temp_dir().join(format!("avro-shell-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");

        settings_file::save(&path, &AvroSettingsState::default()).expect("the profile is written");

        let bar = Rc::new(AvroTopBarController::new().expect("a bar with no display"));
        let dialog = attach_inner(&bar, Some(path.clone()), false)
            .expect("a dialog with no display");

        assert!(bar.window().get_suggestion_dictionary());
        bar.window()
            .invoke_menu_command(String::from("Character mode").into());
        assert!(bar.window().get_suggestion_character());
        assert_eq!(settings::collect(&dialog).phonetic_suggestion_mode, 1);
        assert_eq!(
            settings_file::load(&path).phonetic_suggestion_mode,
            1,
            "the menu did not write the settings file",
        );

        // The missing Avro menu switches are wired to the same record.
        bar.window()
            .invoke_menu_command(String::from("Automatically fix Chandrabindu position").into());
        assert!(!bar.window().get_auto_fix_chandra());
        assert!(!settings::collect(&dialog).auto_fix_chandra_position);
        assert!(!settings_file::load(&path).auto_fix_chandra_position);

        bar.window()
            .invoke_menu_command(String::from("Fixed Keyboard Layout Options").into());
        assert_eq!(dialog.get_active_tab(), shell_options::FIXED);

        dialog.set_active_tab(0);
        bar.window()
            .invoke_menu_command(String::from("Edit/Import Auto Correct entries...").into());
        assert_eq!(dialog.get_active_tab(), shell_options::PHONETIC);

        let mut options = settings::collect(&dialog);
        options.ignore_caps_lock = false;
        settings::apply(&dialog, &options);
        bar.apply_options(&options);
        assert!(!bar.window().get_ignore_capslock());

        // Transparency reaches the bar as the dialog's 0-255 level directly.
        options.semi_transparent = true;
        options.transparency_level = 120.0;
        settings::apply(&dialog, &options);
        bar.apply_options(&options);
        assert_eq!(bar.window().get_transparency_level(), 120);
        assert!(bar.window().get_semi_transparent());

        // Capturing a hotkey writes the dialog field; Esc restores the value
        // from before capture; a conflict asks, and Yes clears the other field.
        settings::apply_capture_commit(&dialog, 1, "F12", "None", |_, _| true);
        assert_eq!(settings::collect(&dialog).hotkey_mode_switch, "F12");
        settings::apply_capture_commit(&dialog, 2, "F12", "None", |_, _| false);
        let collected = settings::collect(&dialog);
        assert_eq!(collected.hotkey_output_toggle, "F8");
        assert_eq!(collected.hotkey_mode_switch, "F12");
        settings::apply_capture_commit(&dialog, 2, "F12", "None", |new, name| {
            assert_eq!(new, "F12");
            assert_eq!(name, "Keyboard Mode Switch");
            true
        });
        let collected = settings::collect(&dialog);
        assert_eq!(collected.hotkey_output_toggle, "F12");
        assert_eq!(collected.hotkey_mode_switch, "");
        settings::apply_capture_commit(&dialog, 3, "F5", "F7", |_, _| true);
        assert_eq!(settings::collect(&dialog).hotkey_spell_checker, "F5");
        settings::apply_capture_commit(&dialog, 3, "", "F7", |_, _| true);
        assert_eq!(settings::collect(&dialog).hotkey_spell_checker, "F7");

        // Applying saves the captured hotkeys and reports it.
        dialog.invoke_apply_settings();
        assert_eq!(dialog.get_status_text(), "Settings saved.");
        let saved = settings_file::load(&path);
        assert_eq!(saved.hotkey_output_toggle, "F12");
        assert_eq!(saved.hotkey_mode_switch, "");

        // The menu shortcuts show the configured text when the option is on.
        bar.window()
            .invoke_menu_command(String::from("Options...").into());
        assert_eq!(dialog.get_active_tab(), shell_options::GENERAL);

        // A global hotkey action changes the same record and the bar.
        let mut options = settings::collect(&dialog);
        options.output_as_ansi = false;
        assert!(shell_options::run_hotkey_action(
            crate::topbar_hotkeys::HotkeyAction::AnsiMode,
            &bar,
            &mut options,
        ));
        assert!(options.output_as_ansi);
        assert!(!bar.window().get_output_unicode());

        // Selecting an ANSI encoding updates the check mark and is saved.
        bar.window()
            .invoke_menu_command(String::from("V2 (Bijoy Modern)").into());
        assert_eq!(bar.window().get_ansi_encoding(), 1);
        assert_eq!(settings_file::load_ansi_encoding(&path), 1);

        // Cancel throws away unapplied edits and releases capture.
        let mut unsaved = settings::collect(&dialog);
        unsaved.show_preview_window = false;
        settings::apply(&dialog, &unsaved);
        dialog.set_capturing_hotkey(3);
        dialog.invoke_cancel_clicked();
        assert!(settings::collect(&dialog).show_preview_window);
        assert_eq!(dialog.get_capturing_hotkey(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
