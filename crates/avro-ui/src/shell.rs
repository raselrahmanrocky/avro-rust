//! A running Top Bar with the Options dialog attached.
//!
//! The dialog owns the options, the bar is a view of them, and the Tools menu is
//! a second way to change them. Nothing polls: Apply writes the file and pushes
//! the state into the bar, and a Tools menu switch changes the same state.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::ComponentHandle as _;

use crate::settings::{self, SettingsWindow};
use crate::settings_file::AvroSettingsState;
use crate::shell_options::{self, Command};
use crate::topbar::AvroTopBarController;

/// Creates the dialog, loads the options into it and into the bar, and wires the
/// menu to it.
///
/// # Errors
///
/// When the dialog cannot be created.
pub fn attach(
    controller: &Rc<AvroTopBarController>,
    path: Option<PathBuf>,
) -> Result<SettingsWindow, slint::PlatformError> {
    let dialog = SettingsWindow::new()?;
    dialog.set_native_chrome(true);
    if let Some(path) = &path {
        settings::load(&dialog, path);
    }
    controller.apply_options(&settings::collect(&dialog));

    if let Some(path) = path.clone() {
        let bar = Rc::clone(controller);
        settings::bind_settings(&dialog, path, move |options| bar.apply_options(&options));
    }

    let enabled = dialog.as_weak();
    let bar = Rc::clone(controller);
    let menu_path = path;
    controller.bind_menu_commands(move |label| {
        let Some(ui) = enabled.upgrade() else {
            return;
        };
        let mut options = settings::collect(&ui);
        match shell_options::menu_command(&label, &mut options) {
            Command::OpensSettings(page) => {
                refresh_skin(&ui, menu_path.as_deref());
                ui.set_active_tab(page);
                let _ = ui.show();
            }
            Command::Changed => {
                settings::apply(&ui, &options);
                bar.apply_options(&options);
                save(menu_path.as_deref(), &options);
            }
            Command::Other => println!("Menu => {label}"),
        }
    });

    Ok(dialog)
}

/// Prints what the bar reports, and writes the two events that are options.
pub fn bind_session(
    controller: &Rc<AvroTopBarController>,
    dialog: &SettingsWindow,
    path: Option<PathBuf>,
) {
    let enabled = dialog.as_weak();
    controller.bind_session_callbacks(
        |is_bangla| {
            println!("Mode => {}", if is_bangla { "Bangla" } else { "English" });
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

/// Takes the skin the bar is showing into the dialog's skin index.
fn refresh_skin(dialog: &SettingsWindow, path: Option<&Path>) {
    let Some(path) = path else {
        return;
    };
    let Some(skin) = crate::topbar_position::load(path).skin else {
        return;
    };
    let Some(index) = shell_options::skin_index_for_id(&skin) else {
        return;
    };
    let mut options = settings::collect(dialog);
    if options.selected_skin_idx == index {
        return;
    }
    options.selected_skin_idx = index;
    settings::apply(dialog, &options);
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

        settings_file::save(
            &path,
            &AvroSettingsState {
                selected_skin_idx: 2,
                ..AvroSettingsState::default()
            },
        )
        .expect("the profile is written");

        let bar = Rc::new(AvroTopBarController::new().expect("a bar with no display"));
        let dialog = attach(&bar, Some(path.clone())).expect("a dialog with no display");

        assert_eq!(settings::collect(&dialog).selected_skin_idx, 2);
        assert_eq!(
            crate::topbar_position::load(&path).skin.as_deref(),
            None,
            "an unloadable skin must not be written to the bar's key",
        );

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

        bar.window()
            .invoke_menu_command(String::from("Fixed Keyboard Layout Options").into());
        assert_eq!(dialog.get_active_tab(), shell_options::FIXED);

        let mut options = settings::collect(&dialog);
        options.ignore_caps_lock = false;
        settings::apply(&dialog, &options);
        bar.apply_options(&options);
        assert!(!bar.window().get_ignore_capslock());

        let mut bar_settings = crate::topbar_position::load(&path);
        bar_settings.skin = Some(String::from("iavro"));
        crate::topbar_position::save(&path, &bar_settings).expect("the bar's key is written");
        bar.window()
            .invoke_menu_command(String::from("Options...").into());
        assert_eq!(
            settings::collect(&dialog).selected_skin_idx,
            3,
            "opening the dialog did not take the bar's skin choice",
        );
        assert_eq!(dialog.get_active_tab(), shell_options::GENERAL);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
