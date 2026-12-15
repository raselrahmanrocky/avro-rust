//! A running Top Bar with the Options dialog attached
//! (`docs/DECISIONS.md` R-D50).
//!
//! The two windows are one program: the dialog owns the options, the bar is a
//! view of them, and the Tools menu is a second way to change them. This module
//! is what joins the three, and it is in the library rather than in the
//! `avro-topbar` demo so a real shell can use it and so it can be tested without
//! a display.
//!
//! Nothing polls. Three callbacks do all the work:
//!
//! * the dialog's **Apply** writes the file and then pushes the record into the
//!   bar ([`crate::settings::bind_settings`]);
//! * a **Tools menu** entry changes the record, pushes it into the bar and
//!   writes it — the menu and the dialog cannot disagree, because they change
//!   the same record through [`crate::shell_options`];
//! * **Output mode** and **Caps Lock**, which the bar switches on its own, are
//!   written back into the record so a later Apply cannot undo them.
//!
//! A skin chosen here and a skin chosen in the picker name the same discovered
//! entry and are applied by the same `set_skin`, which also persists the choice
//! (R-D46). Opening the dialog re-reads that choice, so the reverse direction
//! holds too: pick a skin from the bar, open Options, and the combo shows it.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::ComponentHandle as _;

use crate::settings::{self, SettingsWindow};
use crate::settings_file::DialogSettings;
use crate::shell_options::{self, Command};
use crate::topbar::AvroTopBarController;

/// The skins the dialog offers: the bar's own artwork, then every installed
/// skin, in the picker's order and by the same ids.
///
/// Sharing the ids is the point — a skin chosen in the dialog is applied with
/// the picker's own `set_skin`, so the two cannot diverge into "a skin the bar
/// has" and "a skin the dialog remembers".
#[must_use]
pub fn skin_choices() -> Vec<(String, String)> {
    let mut choices = vec![(
        String::from(shell_options::BUILTIN_SKIN),
        String::from("None (the bar's own artwork)"),
    )];
    for entry in crate::skin::discover().entries {
        choices.push((
            entry.id.as_str().to_owned(),
            String::from(entry.display_name()),
        ));
    }
    choices
}

/// Creates the dialog, loads the options into it and into the bar, and wires the
/// menu to it.
///
/// `path` is the shell's settings file — the same one the bar remembers its
/// position and skin in ([`crate::topbar::settings_file`]), so the dialog and the
/// bar write one file rather than two. `None` means the profile has no file, and
/// then the options last exactly as long as the run does.
///
/// The window is returned rather than kept here: Slint components are handles,
/// and dropping the last handle closes the window.
///
/// # Errors
///
/// When the dialog cannot be created, which is the platform's answer.
pub fn attach(
    controller: &Rc<AvroTopBarController>,
    path: Option<PathBuf>,
) -> Result<SettingsWindow, slint::PlatformError> {
    attach_with_choices(controller, path, skin_choices())
}

/// The same, with the skin list decided by the caller.
///
/// It exists so a shell can offer skins from somewhere else — and so a test can
/// name a skin without depending on what is installed on the machine running it.
///
/// The choices are filled **before** the file is loaded: the skin in the file is
/// an id, and turning an id into the combo's index needs the list. Loading first
/// would leave the combo on its first entry and, worse, the bar on its old skin.
///
/// # Errors
///
/// When the dialog cannot be created, which is the platform's answer.
pub fn attach_with_choices(
    controller: &Rc<AvroTopBarController>,
    path: Option<PathBuf>,
    skin_choices: Vec<(String, String)>,
) -> Result<SettingsWindow, slint::PlatformError> {
    let dialog = SettingsWindow::new()?;
    // A real window is inside the system's frame (R-D48).
    dialog.set_native_chrome(true);
    settings::set_skin_choices(&dialog, &skin_choices);
    // The same rule for the two lists the dialog reads its saved ids against:
    // an ANSI encoding is stored by id and a default layout by label, so both
    // lists have to exist before the file is loaded or the value cannot resolve.
    if let Some(dir) = crate::settings_file::ansi_dir() {
        settings::set_ansi_versions(&dialog, &crate::settings_file::ansi_version_ids(&dir));
    }
    settings::set_layout_choices(&dialog, &crate::topbar::discover_layouts());
    if let Some(path) = &path {
        settings::load(&dialog, path);
    }
    // What the dialog is showing is the record now, so the bar starts there.
    controller.apply_options(&settings::collect(&dialog));

    // Apply writes the file (the dialog does that) and then brings the bar up to
    // date — one call, so the two cannot disagree after an Apply.
    if let Some(path) = path.clone() {
        let bar = Rc::clone(controller);
        settings::bind_settings(&dialog, path, move |options| bar.apply_options(&options));
    }

    // The Tools menu: a switch changes the record, the bar and the file; an
    // "… Options" entry opens this dialog on its own page.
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
                // The menu is where the picker may have changed the skin since
                // this record was written, so reconcile before showing it.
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
///
/// Output mode and Caps Lock are switches on the dialog's pages as well, so
/// changing them from the bar must reach the record; otherwise the next Apply
/// would quietly put them back.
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

/// Takes the skin the bar is actually showing into the dialog's record.
///
/// The picker writes the choice to the `topbar` key (R-D46), not to the dialog's,
/// so opening the dialog is where the two are reconciled. Without this, picking a
/// skin from the bar and then pressing Apply in the dialog would put the old skin
/// back.
fn refresh_skin(dialog: &SettingsWindow, path: Option<&Path>) {
    let Some(path) = path else {
        return;
    };
    let Some(skin) = crate::topbar_position::load(path).skin else {
        return;
    };
    let mut options = settings::collect(dialog);
    if options.skin == skin {
        return;
    }
    options.skin = skin;
    settings::apply(dialog, &options);
}

/// Writes the record, saying so when it cannot.
fn save(path: Option<&Path>, options: &DialogSettings) {
    let Some(path) = path else {
        return;
    };
    if let Err(error) = crate::settings_file::save(path, options) {
        eprintln!("Settings were not saved to {}: {error}", path.display());
    }
}

#[cfg(all(test, feature = "settings-shot"))]
mod tests {
    //! The wiring, exercised end to end with no display.
    //!
    //! The three surfaces are all reachable from a test: the bar's menu is a
    //! Slint callback (`invoke_menu_command`), the dialog's record is read back
    //! with [`crate::settings::collect`], and the file is ordinary JSON. So the
    //! claim "the menu and the dialog change one record" is checked rather than
    //! reasoned about — and one test holds all of it, because a process has one
    //! Slint platform.

    use std::rc::Rc;

    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, PlatformError, WindowAdapter};

    use super::*;
    use crate::settings_file::{self, SuggestionMode};

    /// A platform whose windows are never drawn into.
    struct Headless {
        /// The adapter every component is created on.
        window: Rc<MinimalSoftwareWindow>,
    }

    impl Platform for Headless {
        /// Hands each component the one window this test made.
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

        // A profile that names a skin the way the dialog stores one: by id, not
        // by label. The list is handed in rather than discovered, so the test
        // does not depend on what is installed on the machine running it.
        crate::settings_file::save(
            &path,
            &crate::settings_file::DialogSettings {
                skin: String::from("installed-skin"),
                ..crate::settings_file::DialogSettings::default()
            },
        )
        .expect("the profile is written");

        let bar = Rc::new(AvroTopBarController::new().expect("a bar with no display"));
        let choices = vec![
            (String::from("none"), String::from("None")),
            (String::from("installed-skin"), String::from("Installed")),
        ];
        let dialog = attach_with_choices(&bar, Some(path.clone()), choices.clone())
            .expect("a dialog with no display");

        // The Interface page offers the list it was given, not a fixed one.
        assert_eq!(
            crate::settings::skin_choice_count(&dialog),
            choices.len(),
            "the combo was not filled from the skin list",
        );

        // The saved skin resolved to the combo's entry, so the dialog shows the
        // skin the profile names rather than the first entry — the ordering
        // `attach` gets right by filling the list before loading the file.
        assert_eq!(
            crate::settings::collect(&dialog).skin,
            "installed-skin",
            "the saved skin did not resolve against the list the shell filled",
        );
        // A skin the bar cannot load is *not* remembered: the picker's own rule
        // is "resolve and load first, then persist" (R-D46), and this test has
        // no such skin on disk, so the bar keeps its artwork and writes nothing.
        // The positive case is exercised on a machine with the skin installed.
        assert_eq!(
            crate::topbar_position::load(&path).skin.as_deref(),
            None,
            "an unloadable skin must not be written to the bar's key",
        );

        // A Tools menu switch moves the bar, the record and the file together.
        assert!(bar.window().get_suggestion_dictionary());
        bar.window()
            .invoke_menu_command(String::from("Character mode").into());
        assert!(
            bar.window().get_suggestion_character(),
            "the bar did not follow the menu",
        );
        assert_eq!(
            crate::settings::collect(&dialog).phonetic_suggestion_mode,
            SuggestionMode::Character,
            "the dialog's record did not follow the menu",
        );
        assert_eq!(
            settings_file::load(&path).phonetic_suggestion_mode,
            SuggestionMode::Character,
            "the menu did not write the settings file",
        );

        // An "… Options" entry opens the dialog on the page it names.
        bar.window()
            .invoke_menu_command(String::from("Fixed Keyboard Layout Options").into());
        assert_eq!(
            dialog.get_active_tab(),
            crate::shell_options::FIXED,
            "the dialog did not open on the Fixed Layouts page",
        );

        // The dialog's own switches reach the bar when the record is pushed, so
        // Apply after a menu change cannot undo it.
        let mut options = crate::settings::collect(&dialog);
        options.ignore_caps_lock = false;
        crate::settings::apply(&dialog, &options);
        bar.apply_options(&options);
        assert!(!bar.window().get_ignore_capslock());

        // The picker stores a skin under the bar's own key (R-D46). Opening the
        // dialog has to take that choice into the record, or an Apply after
        // picking a skin from the bar would put the old one back.
        //
        // A real picker only chooses an id that is installed, and the combo is
        // filled from the same inventory, so the test installs its choice the
        // same way `attach` does rather than writing an id nothing offers.
        crate::settings::set_skin_choices(
            &dialog,
            &[
                (String::from("none"), String::from("None")),
                (
                    String::from("picked-from-the-bar"),
                    String::from("Picked from the bar"),
                ),
            ],
        );
        let mut bar_settings = crate::topbar_position::load(&path);
        bar_settings.skin = Some(String::from("picked-from-the-bar"));
        crate::topbar_position::save(&path, &bar_settings).expect("the bar's key is written");
        bar.window()
            .invoke_menu_command(String::from("Options...").into());
        assert_eq!(
            crate::settings::collect(&dialog).skin,
            "picked-from-the-bar",
            "opening the dialog did not take the bar's skin choice",
        );
        assert_eq!(dialog.get_active_tab(), crate::shell_options::GENERAL);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
