//! The Top Bar's gear button menu, as a real Win32 popup menu.
//!
//! The bar's menus are drawn inside the window by `ui/topbar.slint`. The Tools
//! menu is not: it is an `HMENU` tracked by `TrackPopupMenuEx`, so its rows get
//! the system's own check/radio glyphs, its icon column takes the premultiplied
//! icon bitmaps, and the ANSI encoding list opens its context menu on a right
//! click through `WM_MENURBUTTONUP` + `TPM_RECURSE`.
//!
//! This module is the seam between the two halves. It does **not** own a second
//! dispatch table: it reads the shell's options into
//! [`native_menu::MenuState`], shows the menu, and then reports the chosen row
//! through the same `menu-command` / `context-command` callbacks the Slint rows
//! already use. A row therefore behaves identically whichever way it was
//! clicked, and there is only one place to change when a row's meaning changes.
//!
//! The popup is owned by the live Top Bar window, never a hidden host window:
//! Windows plays its error beep when a click lands on a window that is not the
//! menu's owner. The bar window's subclass forwards the menu notifications
//! (`WM_MEASUREITEM`, `WM_DRAWITEM`, `WM_MENURBUTTONUP`) to `native_menu`.
//!
//! It is behind `native-menu`, which `topbar` enables.

use std::cell::RefCell;

use crate::native_menu::{Action, MenuChoice, MenuState};
use crate::settings_file::{self, AvroSettingsState};

/// The gear button's rectangle inside the bar, in logical pixels.
///
/// It is the `"tools"` control of `ui/topbar.slint` (`x: 156, y: 0, w: 30,
/// h: 30`). The menu hangs from the button's bottom edge, so a click on the gear
/// opens the menu under it rather than at the pointer, which is where the
/// original opens it.
pub const GEAR_RECT: (f32, f32, f32, f32) = (156.0, 0.0, 30.0, 30.0);

/// The options the menu is built from, read from the shell's record.
///
/// The encoding rows come from [`settings_file::ansi_encoding_menu_labels`],
/// the same discovery the Slint menu and the Settings dialog use: the labels of
/// the mapping files found at run time, or a single `Default` row when none
/// exist. Passing them in is what keeps `native_menu` free of `avro-config`.
#[must_use]
pub fn menu_state(options: &AvroSettingsState) -> MenuState {
    let encodings = settings_file::ansi_encoding_menu_labels();
    let checked = encodings
        .iter()
        .position(|label| label.eq_ignore_ascii_case(&options.ansi_encoding))
        .unwrap_or(0);
    MenuState {
        output_unicode: !options.output_as_ansi,
        ignore_capslock: options.ignore_caps_lock,
        checked_encoding: checked,
        encodings,
    }
}

/// The screen position the menu opens at, for a bar window at `position`.
///
/// The bar is positioned in physical pixels while its controls are laid out in
/// logical ones, so the gear's rectangle is scaled by the window's factor. The
/// original anchors the popup at the control's bottom edge with no extra gap:
/// `Popup(Left + ImgButtonTools.Left, Top + ImgButtonTools.Top + ImgButtonTools.Height)`.
#[must_use]
pub fn menu_anchor(position: (i32, i32), scale: f32) -> (i32, i32) {
    let (x, _, _, height) = GEAR_RECT;
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let left = (x * scale).round() as i32;
    let top = (height * scale).round() as i32;
    (position.0 + left, position.1 + top)
}

/// The `menu-command` label a row produces, when it is a Tools row.
///
/// The labels are the ones `shell_options::menu_command` already answers, so the
/// native menu and the Slint menu reach the same code.
#[must_use]
pub fn menu_label(choice: &MenuChoice) -> Option<String> {
    Some(match choice.action {
        Action::SelectEncoding(index) => {
            let labels = settings_file::ansi_encoding_menu_labels();
            labels.get(index)?.clone()
        }
        Action::ImportMapping => String::from(crate::native_menu::IMPORT_MAPPING_LABEL),
        Action::Toggle(option) => option.dispatch_label().to_owned(),
        Action::Launch(tool) => tool.to_owned(),
        Action::OpenSettings(page) => match page {
            crate::native_menu::SettingsPage::General => String::from("Options..."),
            crate::native_menu::SettingsPage::Phonetic => {
                if choice.label.contains("Auto Correct") {
                    choice.label.clone()
                } else {
                    String::from("Avro Phonetic Options")
                }
            }
            crate::native_menu::SettingsPage::Fixed => {
                String::from("Fixed Keyboard Layout Options")
            }
            crate::native_menu::SettingsPage::Hotkeys => String::from("Options..."),
        },
        Action::OpenUrl(_) => String::from("Check for Update"),
        Action::OutputUnicode | Action::OutputAnsi | Action::ToggleIgnoreCapsLock => {
            choice.label.clone()
        }
        // A context action is not a Tools row; it has its own callback.
        Action::EncodingAction { .. } => return None,
    })
}

/// The `context-command` arguments a right-click row produces.
///
/// The action name is the caption `shell_options::context_command` matches, and
/// the target is the encoding row the right click landed on.
#[must_use]
pub fn context_arguments(choice: &MenuChoice) -> Option<(String, String, String)> {
    let Action::EncodingAction { action, .. } = choice.action else {
        return None;
    };
    let target = choice.target.clone()?;
    Some((action.label().to_owned(), target, String::from("ansi")))
}

/// Owns the bar's native menu options and resolves the Top Bar menu owner.
///
/// The menu is tracked against the live Top Bar window itself. Windows then
/// treats clicks on the bar as clicks on the menu's owner (no error beep and the
/// dismissing click reaches the bar controls), and the bar window's subclass
/// forwards the menu notifications to `native_menu`.
pub struct ToolsMenuHost {
    /// The options the last menu was built from, kept so a row that changes them
    /// can be reported with the state it was shown in.
    state: RefCell<MenuState>,
}

impl ToolsMenuHost {
    /// Creates the menu host for the bar.
    #[must_use]
    pub fn create() -> Option<Self> {
        Some(Self {
            state: RefCell::new(MenuState::default()),
        })
    }

    /// The Top Bar window handle that owns the popup menu.
    ///
    /// Returns `0` until the bar window exists; callers treat that as "no
    /// menu", exactly as `native_menu` does for an invalid handle.
    #[must_use]
    pub fn hwnd(&self) -> isize {
        crate::topbar_transparency::top_bar_hwnd().unwrap_or(0)
    }

    /// Shows the menu at a screen position and returns the chosen row.
    ///
    /// The call blocks while the menu is up, exactly as the Slint panel did. The
    /// options are only read here: the shell applies the row and persists the
    /// result, so the bar never holds a second copy of the record.
    pub fn show(&self, x: i32, y: i32, options: &AvroSettingsState) -> Option<MenuChoice> {
        let state = menu_state(options);
        *self.state.borrow_mut() = state.clone();
        crate::native_menu::show_tools_menu(self.hwnd(), x, y, &state)
    }

    /// The command the shell should run for `choice`, ready for the bar's
    /// `menu-command` or `context-command` callback.
    ///
    /// Exactly one of the two arms is taken, which is why they are returned
    /// together rather than as two separate checks at the call site.
    #[must_use]
    pub fn commands_for(choice: &MenuChoice) -> Option<ToolsCommand> {
        if let Some((action, target, kind)) = context_arguments(choice) {
            return Some(ToolsCommand::Context {
                action,
                target,
                kind,
            });
        }
        menu_label(choice).map(ToolsCommand::Menu)
    }
}

/// What the bar should ask the shell to do for a chosen row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolsCommand {
    /// Feed this caption into the bar's existing `menu-command` callback.
    Menu(String),
    /// Feed these arguments into the bar's existing `context-command` callback.
    Context {
        /// The action caption (`Edit`, `Import`, …).
        action: String,
        /// The encoding row it belongs to.
        target: String,
        /// Always `"ansi"`: only encoding rows open a context menu.
        kind: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_menu::{EncodingAction, SettingsPage};

    fn choice(action: Action, label: &str, target: Option<&str>) -> MenuChoice {
        MenuChoice {
            action,
            label: String::from(label),
            target: target.map(String::from),
        }
    }

    #[test]
    fn the_menu_state_reads_the_shells_options() {
        let options = AvroSettingsState {
            output_as_ansi: true,
            ignore_caps_lock: false,
            ..AvroSettingsState::default()
        };
        let state = menu_state(&options);
        assert!(!state.output_unicode, "ANSI is checked");
        assert!(!state.ignore_capslock);
        // The rows are the discovered labels, never an empty list.
        assert!(!state.encodings.is_empty());
        assert!(state.checked_encoding < state.encodings.len());
    }

    #[test]
    fn the_checked_row_follows_the_saved_encoding() {
        let labels = settings_file::ansi_encoding_menu_labels();
        let last = labels.len() - 1;
        let options = AvroSettingsState {
            ansi_encoding: labels[last].clone(),
            ..AvroSettingsState::default()
        };
        let state = menu_state(&options);
        assert_eq!(state.checked_encoding, last);
        assert_eq!(state.checked_label(), Some(labels[last].clone()));
    }

    #[test]
    fn an_unknown_saved_encoding_checks_the_first_row() {
        let options = AvroSettingsState {
            ansi_encoding: String::from("Not A Mapping"),
            ..AvroSettingsState::default()
        };
        assert_eq!(menu_state(&options).checked_encoding, 0);
    }

    #[test]
    fn the_gear_anchor_scales_with_the_window() {
        assert_eq!(menu_anchor((100, 50), 1.0), (256, 80));
        assert_eq!(menu_anchor((100, 50), 2.0), (412, 110));
        // A nonsense scale factor falls back to 100% rather than panicking.
        assert_eq!(menu_anchor((0, 0), f32::NAN), (156, 30));
        assert_eq!(menu_anchor((0, 0), 0.0), (156, 30));
    }

    #[test]
    fn an_encoding_row_becomes_its_own_caption() {
        let labels = settings_file::ansi_encoding_menu_labels();
        let first = choice(Action::SelectEncoding(0), "ignored", None);
        assert_eq!(menu_label(&first), Some(labels[0].clone()));
        // An index past the discovered rows produces nothing rather than a panic.
        let far = choice(Action::SelectEncoding(999), "x", None);
        assert_eq!(menu_label(&far), None);
    }

    #[test]
    fn a_switch_row_reuses_the_shell_caption() {
        use crate::native_menu::MenuOption;
        assert_eq!(
            menu_label(&choice(
                Action::Toggle(MenuOption::CharacterMode),
                "Character mode",
                None
            )),
            Some(String::from("Character mode"))
        );
        assert_eq!(
            menu_label(&choice(
                Action::ToggleIgnoreCapsLock,
                "Ignore Caps Lock for Bangla typing",
                None
            )),
            Some(String::from("Ignore Caps Lock for Bangla typing"))
        );
    }

    #[test]
    fn the_settings_rows_open_the_pages_the_shell_knows() {
        assert_eq!(
            menu_label(&choice(
                Action::OpenSettings(SettingsPage::Phonetic),
                "Avro Phonetic Options",
                None
            )),
            Some(String::from("Avro Phonetic Options"))
        );
        assert_eq!(
            menu_label(&choice(
                Action::OpenSettings(SettingsPage::Fixed),
                "Fixed Keyboard Layout Options",
                None
            )),
            Some(String::from("Fixed Keyboard Layout Options"))
        );
    }

    #[test]
    fn a_context_row_becomes_context_arguments() {
        let choice = choice(
            Action::EncodingAction {
                action: EncodingAction::Delete,
                index: 2,
            },
            "Delete",
            Some("V3 (STM & Soumili)"),
        );
        assert_eq!(menu_label(&choice), None, "a context row is not a menu row");
        assert_eq!(
            context_arguments(&choice),
            Some((
                String::from("Delete"),
                String::from("V3 (STM & Soumili)"),
                String::from("ansi")
            ))
        );
        assert_eq!(
            ToolsMenuHost::commands_for(&choice),
            Some(ToolsCommand::Context {
                action: String::from("Delete"),
                target: String::from("V3 (STM & Soumili)"),
                kind: String::from("ansi"),
            })
        );
    }

    #[test]
    fn a_context_row_without_a_target_is_dropped() {
        let choice = choice(
            Action::EncodingAction {
                action: EncodingAction::Delete,
                index: 0,
            },
            "Delete",
            None,
        );
        assert_eq!(context_arguments(&choice), None);
        assert_eq!(ToolsMenuHost::commands_for(&choice), None);
    }

    #[test]
    fn the_import_row_requests_mapping_import() {
        let import_choice = choice(
            Action::ImportMapping,
            crate::native_menu::IMPORT_MAPPING_LABEL,
            None,
        );
        assert_eq!(
            menu_label(&import_choice),
            Some(String::from("Import Mapping..."))
        );
        let Some(ToolsCommand::Menu(label)) = ToolsMenuHost::commands_for(&import_choice) else {
            panic!("the import row must become a menu command");
        };
        let mut options = AvroSettingsState::default();
        assert_eq!(
            crate::shell_options::menu_command(&label, &mut options),
            crate::shell_options::Command::AnsiImport
        );
        assert_eq!(options, AvroSettingsState::default());
    }

    #[test]
    fn a_menu_row_becomes_a_menu_command() {
        let choice = choice(Action::SelectEncoding(0), "x", None);
        let command = ToolsMenuHost::commands_for(&choice);
        assert!(matches!(command, Some(ToolsCommand::Menu(_))));
    }

    #[test]
    fn test_native_menu_encoding_selection_updates_config() {
        let labels = settings_file::ansi_encoding_menu_labels();
        assert!(
            labels.len() > 3,
            "the shipped V1..V7 mappings are discovered: {labels:?}"
        );
        let target = String::from("V2 (Bijoy Modern)");
        assert_eq!(labels[1], target);
        let dir = std::env::temp_dir().join(format!("avro-tools-menu-ansi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let mut options = AvroSettingsState {
            ansi_encoding: labels[3].clone(),
            ..AvroSettingsState::default()
        };
        settings_file::save(&path, &options).expect("the initial profile is written");

        // A native Tools menu row resolves to Action::SelectEncoding(1), whose
        // caption drives the same menu command the shell handles.
        let selected = choice(Action::SelectEncoding(1), "ignored", None);
        let Some(ToolsCommand::Menu(label)) = ToolsMenuHost::commands_for(&selected) else {
            panic!("the encoding row must become a menu command");
        };
        assert_eq!(label, target);
        assert_eq!(
            crate::shell_options::menu_command(&label, &mut options),
            crate::shell_options::Command::SetAnsiEncoding(1)
        );
        assert_eq!(options.ansi_encoding, target);
        settings_file::save(&path, &options).expect("the selected encoding is persisted");

        let saved = settings_file::load(&path);
        assert_eq!(saved.ansi_encoding, target);
        let root: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("the profile is readable"))
                .expect("the profile is JSON");
        assert_eq!(root["ansi_encoding"], serde_json::json!(target));
        assert_eq!(
            root["config"]["output"]["ansi_encoding"],
            serde_json::json!(target)
        );
        let next = menu_state(&saved);
        assert_eq!(next.checked_encoding, 1);
        assert_eq!(next.checked_label(), Some(target));
        assert_eq!(
            crate::native_menu::active_encoding_icon(next.checked_encoding),
            "ansi-v2.png"
        );
        let parent_icon =
            crate::native_menu::tools_rows(&next)
                .into_iter()
                .find_map(|row| match row {
                    crate::native_menu::Row::Submenu { label, icon, .. }
                        if label == crate::native_menu::ANSI_SUBMENU_LABEL =>
                    {
                        Some(icon)
                    }
                    _ => None,
                });
        assert_eq!(parent_icon, Some(Some("ansi-v2.png")));
    }
}
