//! Native Windows popup menus (`HMENU`) for the Top Bar.
//!
//! The bar's current menus are drawn by `ui/topbar.slint`. This module is the
//! native implementation: it builds the real Win32 hierarchy, tracks it with
//! `TrackPopupMenuEx`, and answers the item context menu through
//! `WM_MENURBUTTONUP`.
//!
//! # Why the third level is not a submenu
//!
//! `Select ANSI Encoding > V3 (STM & Soumili) > Edit …` looks like three levels
//! of `MIIM_SUBMENU`, and it is not. The third level opens on a **right click**
//! on an encoding row, at the pointer, while the encoding menu is still up. That
//! is Microsoft's documented use of `WM_MENURBUTTONUP` and `TPM_RECURSE`: the
//! message names the item and the menu that were right-clicked, and
//! `TPM_RECURSE` is the flag that displays a popup while another menu is active.
//!
//! Encoding rows therefore carry **no** `MIIM_SUBMENU`, no arrow, and no
//! left-click expansion. They carry `WM_MENURBUTTONUP`.
//!
//! # Entry point
//!
//! [`show_tools_menu`] is the whole public surface the bar needs:
//!
//! ```text
//! if let Some(choice) = show_tools_menu(hwnd, x, y, &MenuState::default()) {
//!     match choice.action { /* apply */ }
//! }
//! ```
//!
//! It blocks until the menu closes, like `TrackPopupMenuEx` itself, and returns
//! `None` when the user cancelled. To replace the Slint Tools menu, pass the gear
//! button's screen position and route [`MenuChoice`] into
//! `shell_options::menu_command`.
//!
//! # Ownership
//!
//! [`ToolsMenu`] owns the hierarchy and `DestroyMenu`s it when dropped. Its
//! [`MenuBitmaps`] registry owns every `HBITMAP` and deletes them after the menu
//! handles, so no GDI object outlives the menu that reads it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::icon_loader::{IconPixels, IconSource, MenuBitmaps};

/// The caption of the submenu whose rows answer right clicks.
pub const ANSI_SUBMENU_LABEL: &str = "Select ANSI Encoding";

/// The command id of the first "Select ANSI Encoding" row.
///
/// Encoding rows use `CMD_ENCODING_BASE + index` so their ids stay distinct
/// from the root menu's sequential ids and from zero (which Win32 treats as no
/// command).
pub const CMD_ENCODING_BASE: u32 = 2000;

/// The command id of the import row at the bottom of the ANSI submenu.
pub const CMD_IMPORT_MAPPING: u32 = 3000;

/// The id of the separator above the ANSI submenu's import row.
const CMD_ANSI_SEPARATOR: u32 = 2999;

/// The caption of the import row at the bottom of the ANSI submenu.
pub const IMPORT_MAPPING_LABEL: &str = "Import Mapping...";

/// The seven shipped encoding rows, in the original's order.
pub const SHIPPED_ENCODINGS: [&str; 7] = [
    "V1 (Avro & Bijoy 2003)",
    "V2 (Bijoy Modern)",
    "V3 (STM & Soumili)",
    "V4 (Perfect Typist)",
    "V5 (SRV & Samit & TopType)",
    "V6 (BanglaPedia-Lekhoni)",
    "V7 (AdarshaLipi-Proshika)",
];

/// The menu asset folder's seven numbered encoding icons.
pub const ENCODING_ICONS: [&str; 7] = [
    "ansi-v1.png",
    "ansi-v2.png",
    "ansi-v3.png",
    "ansi-v4.png",
    "ansi-v5.png",
    "ansi-v6.png",
    "ansi-v7.png",
];

/// The icon size a menu falls back to when no window is given.
const FALLBACK_ICON_SIZE: u32 = 16;

/// What the Tools menu shows, as the shell's options currently stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuState {
    /// `true` checks "Output as Unicode", `false` checks "Output as ANSI".
    pub output_unicode: bool,
    /// Whether Caps Lock is ignored while typing Bangla.
    pub ignore_capslock: bool,
    /// The encoding row that carries the check mark, by index.
    pub checked_encoding: usize,
    /// The encoding rows, in menu order. Empty uses the shipped seven.
    pub encodings: Vec<String>,
}

impl Default for MenuState {
    fn default() -> Self {
        Self {
            output_unicode: true,
            ignore_capslock: true,
            // The original ships with V3 selected.
            checked_encoding: 2,
            encodings: Vec::new(),
        }
    }
}

impl MenuState {
    /// The encoding labels the menu builds, falling back to the shipped list.
    #[must_use]
    pub fn encoding_labels(&self) -> Vec<String> {
        if self.encodings.is_empty() {
            SHIPPED_ENCODINGS
                .iter()
                .map(|label| (*label).to_owned())
                .collect()
        } else {
            self.encodings.clone()
        }
    }

    /// The encoding label the check mark is on, if the index names a row.
    #[must_use]
    pub fn checked_label(&self) -> Option<String> {
        self.encoding_labels().get(self.checked_encoding).cloned()
    }
}

/// A Settings dialog page a menu row can open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPage {
    /// The General page (`0`).
    General,
    /// The Global Hotkeys page (`2`).
    Hotkeys,
    /// The Avro Phonetic page (`4`).
    Phonetic,
    /// The Fixed Layouts page (`5`).
    Fixed,
}

impl SettingsPage {
    /// The page index the Settings dialog takes.
    #[must_use]
    pub fn index(self) -> i32 {
        match self {
            Self::General => 0,
            Self::Hotkeys => 2,
            Self::Phonetic => 4,
            Self::Fixed => 5,
        }
    }
}

/// The right-click actions an encoding row offers, in menu order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodingAction {
    /// Edit the mapping file.
    Edit,
    /// Export this mapping.
    Export,
    /// Reveal the mapping folder.
    Locate,
    /// Check for a newer Avro release.
    CheckForUpdate,
    /// Show the mapping's description.
    ReadDescription,
    /// Assign a direct shortcut to this encoding.
    SetDirectShortcut,
    /// Delete this mapping.
    Delete,
}

impl EncodingAction {
    /// Every action, in the order the context menu shows them.
    pub const ALL: [Self; 7] = [
        Self::Edit,
        Self::Export,
        Self::Locate,
        Self::CheckForUpdate,
        Self::ReadDescription,
        Self::SetDirectShortcut,
        Self::Delete,
    ];

    /// The caption the context menu shows.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Edit => "Edit",
            Self::Export => "Export",
            Self::Locate => "Locate",
            Self::CheckForUpdate => "Check For Update",
            Self::ReadDescription => "Read Description",
            Self::SetDirectShortcut => "Set Direct Shortcut",
            Self::Delete => "Delete",
        }
    }

    /// The icon asset that belongs to this action.
    #[must_use]
    pub fn asset(self) -> &'static str {
        match self {
            Self::Edit => "context-edit.svg",
            Self::Export => "context-export.svg",
            Self::Locate => "context-locate.svg",
            Self::CheckForUpdate => "context-update.svg",
            Self::ReadDescription => "context-description.svg",
            Self::SetDirectShortcut => "context-shortcut.svg",
            Self::Delete => "context-delete.svg",
        }
    }

    /// The action at a context menu position.
    #[must_use]
    pub fn at(position: usize) -> Option<Self> {
        Self::ALL.get(position).copied()
    }
}

/// What a menu row does when it is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Check "Output as Unicode".
    OutputUnicode,
    /// Check "Output as ANSI".
    OutputAnsi,
    /// Check one encoding row.
    SelectEncoding(usize),
    /// Import an ANSI mapping file.
    ImportMapping,
    /// Flip "Ignore Caps Lock for Bangla typing".
    ToggleIgnoreCapsLock,
    /// Launch a companion tool by its menu name.
    Launch(&'static str),
    /// Open the Settings dialog on a page.
    OpenSettings(SettingsPage),
    /// Open a web address.
    OpenUrl(&'static str),
    /// Flip one of the options switches.
    Toggle(MenuOption),

    /// One of the right-click actions on an encoding row.
    EncodingAction {
        /// The action that was chosen.
        action: EncodingAction,
        /// The encoding row it belongs to.
        index: usize,
    },
}

/// A switch one of the options submenus can flip.
///
/// [`Option::dispatch_label`] is the exact caption `shell_options::menu_command`
/// understands, so a native choice and a Slint choice reach the same code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuOption {
    /// Show the suggestion preview window.
    ShowPreviewWindow,
    /// Use dictionary mode suggestions.
    DictionaryMode,
    /// Use character mode suggestions.
    CharacterMode,
    /// Use classic phonetic with no suggestions.
    ClassicPhonetic,
    /// Use Tab to browse suggestions.
    UseTabForSuggestions,
    /// Remember the chosen suggestion.
    RememberMyChoice,
    /// Type a dot with the pipe key.
    PipeKeyTypesDot,
    /// Type Jo+Nukta with Shift+J.
    JoNuktaWithShiftJ,
    /// Enable auto correct.
    EnableAutoCorrect,
    /// Use modern style typing in fixed layouts.
    ModernStyleTyping,
    /// Use old style typing in fixed layouts.
    OldStyleTyping,
    /// Enable old style reph in modern typing.
    OldStyleReph,
    /// Enable automatic vowel forming.
    AutomaticVowelForming,
    /// Fix the Chandrabindu position automatically.
    FixChandrabindu,
    /// Allow Bangla in the number pad.
    BanglaInNumberPad,
}

impl MenuOption {
    /// The label the shell's `menu_command` understands.
    #[must_use]
    pub fn dispatch_label(self) -> &'static str {
        match self {
            Self::ShowPreviewWindow => "Show Preview Window",
            Self::DictionaryMode => "Dictionary mode",
            Self::CharacterMode => "Character mode",
            Self::ClassicPhonetic => "Classic phonetic",
            Self::UseTabForSuggestions => "Use Tab for suggestions",
            Self::RememberMyChoice => "Remember my choice",
            Self::PipeKeyTypesDot => "Pipe key types Dot",
            Self::JoNuktaWithShiftJ => "Jo+Nukta with Shift+J",
            Self::EnableAutoCorrect => "Enable Auto Correct",
            Self::ModernStyleTyping => "Modern Style Typing",
            Self::OldStyleTyping => "Old Style Typing",
            Self::OldStyleReph => "Old Style Reph",
            Self::AutomaticVowelForming => "Automatic Vowel Forming",
            Self::FixChandrabindu => "Automatically fix Chandrabindu position",
            Self::BanglaInNumberPad => "Bangla in NumberPad",
        }
    }
}

/// What the user chose in the Tools menu or its context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuChoice {
    /// The action the row carries.
    pub action: Action,
    /// The caption of the row that was chosen.
    pub label: String,
    /// The encoding row a context action belongs to, if any.
    pub target: Option<String>,
}

impl MenuChoice {
    /// The Tools menu caption the shell's label-based dispatch understands.
    ///
    /// A context action has no Tools row, so it keeps its own caption and the
    /// shell routes it through `shell_options::context_command`.
    #[must_use]
    pub fn dispatch_label(&self) -> &str {
        match self.action {
            Action::Toggle(option) => option.dispatch_label(),
            Action::EncodingAction { action, .. } => action.label(),
            _ => &self.label,
        }
    }

    /// Whether this choice came from the right-click context menu.
    #[must_use]
    pub fn is_encoding_action(&self) -> bool {
        matches!(self.action, Action::EncodingAction { .. })
    }
}

/// Whether a row shows a check mark or a radio bullet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckKind {
    /// A check mark, for an independent switch.
    Check(bool),
    /// A radio bullet, for one of a set.
    Radio(bool),
}

/// One node of the menu model, independent of Win32.
///
/// This is the specification the window builds from and what the tests pin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// A command row.
    Item {
        /// The caption.
        label: String,
        /// What choosing it does.
        action: Action,
        /// The check or radio state the row starts in.
        check: Option<CheckKind>,
        /// The icon asset, relative to the menu folder.
        icon: Option<&'static str>,
    },
    /// A horizontal rule.
    Separator,
    /// A row that opens another menu.
    Submenu {
        /// The caption.
        label: String,
        /// The icon asset, relative to the menu folder.
        icon: Option<&'static str>,
        /// The rows the submenu holds.
        rows: Vec<Row>,
    },
}

impl Row {
    /// A command row without a check mark.
    fn item(label: &str, action: Action, icon: Option<&'static str>) -> Self {
        Self::Item {
            label: label.to_owned(),
            action,
            check: None,
            icon,
        }
    }

    /// A command row with a check or radio state.
    fn checked(label: &str, action: Action, check: CheckKind, icon: Option<&'static str>) -> Self {
        Self::Item {
            label: label.to_owned(),
            action,
            check: Some(check),
            icon,
        }
    }
}

/// The Tools menu's rows, in the original's order.
///
/// The root menu, the "Select ANSI Encoding" submenu (whose rows answer
/// `WM_MENURBUTTONUP`), the two options submenus, and "Options...". Keeping this
/// as data is what lets a test pin the whole structure without a window.
#[must_use]
pub fn tools_rows(state: &MenuState) -> Vec<Row> {
    vec![
        Row::checked(
            "Output as Unicode",
            Action::OutputUnicode,
            CheckKind::Radio(state.output_unicode),
            None,
        ),
        Row::checked(
            "Output as ANSI",
            Action::OutputAnsi,
            CheckKind::Radio(!state.output_unicode),
            None,
        ),
        Row::Submenu {
            label: ANSI_SUBMENU_LABEL.to_owned(),
            // The parent row shows the numbered icon of the *active* encoding,
            // so the closed menu already says which one is selected.
            icon: Some(active_encoding_icon(state.checked_encoding)),
            rows: encoding_rows(state),
        },
        Row::checked(
            "Ignore Caps Lock for Bangla typing",
            Action::ToggleIgnoreCapsLock,
            CheckKind::Check(state.ignore_capslock),
            None,
        ),
        Row::Separator,
        Row::item(
            "Avro Text Converter",
            Action::Launch("Avro Text Converter"),
            Some("converter.ico"),
        ),
        Row::item(
            "Keyboard Layout Editor",
            Action::Launch("Keyboard Layout Editor"),
            Some("layout-editor.png"),
        ),
        Row::item(
            "Skin Designer",
            Action::Launch("Skin Designer"),
            Some("skin-designer.png"),
        ),
        Row::item(
            "Spell checker...",
            Action::Launch("Spell checker..."),
            Some("spell-checker.png"),
        ),
        Row::Separator,
        Row::Submenu {
            label: "Avro Phonetic Options".to_owned(),
            icon: Some("phonetic.png"),
            rows: vec![
                Row::checked(
                    "Show Preview Window",
                    Action::Toggle(MenuOption::ShowPreviewWindow),
                    CheckKind::Check(true),
                    None,
                ),
                Row::checked(
                    "Dictionary mode",
                    Action::Toggle(MenuOption::DictionaryMode),
                    CheckKind::Radio(true),
                    None,
                ),
                Row::checked(
                    "Character mode",
                    Action::Toggle(MenuOption::CharacterMode),
                    CheckKind::Radio(false),
                    None,
                ),
                Row::checked(
                    "Classic phonetic",
                    Action::Toggle(MenuOption::ClassicPhonetic),
                    CheckKind::Radio(false),
                    None,
                ),
                Row::checked(
                    "Use Tab for suggestions",
                    Action::Toggle(MenuOption::UseTabForSuggestions),
                    CheckKind::Check(true),
                    None,
                ),
                Row::checked(
                    "Remember my choice",
                    Action::Toggle(MenuOption::RememberMyChoice),
                    CheckKind::Check(true),
                    None,
                ),
                Row::Separator,
                Row::checked(
                    "Pipe key types Dot",
                    Action::Toggle(MenuOption::PipeKeyTypesDot),
                    CheckKind::Check(false),
                    None,
                ),
                Row::checked(
                    "Jo+Nukta with Shift+J",
                    Action::Toggle(MenuOption::JoNuktaWithShiftJ),
                    CheckKind::Check(true),
                    None,
                ),
                Row::Separator,
                Row::checked(
                    "Enable Auto Correct",
                    Action::Toggle(MenuOption::EnableAutoCorrect),
                    CheckKind::Check(true),
                    None,
                ),
                Row::item(
                    "Edit/Import Auto Correct entries...",
                    Action::OpenSettings(SettingsPage::Phonetic),
                    None,
                ),
            ],
        },
        Row::Submenu {
            label: "Fixed Keyboard Layout Options".to_owned(),
            icon: None,
            rows: vec![
                Row::checked(
                    "Use \"Modern Style Typing\" in fixed keyboard layouts",
                    Action::Toggle(MenuOption::ModernStyleTyping),
                    CheckKind::Radio(true),
                    None,
                ),
                Row::checked(
                    "Use \"Old Style Typing\" in fixed keyboard layouts",
                    Action::Toggle(MenuOption::OldStyleTyping),
                    CheckKind::Radio(false),
                    None,
                ),
                Row::checked(
                    "Enable \"Old Style Reph\" (In Modern Typing Style)",
                    Action::Toggle(MenuOption::OldStyleReph),
                    CheckKind::Check(true),
                    None,
                ),
                Row::checked(
                    "Enable \"Automatic Vowel Forming\" (In Modern Typing Style)",
                    Action::Toggle(MenuOption::AutomaticVowelForming),
                    CheckKind::Check(true),
                    None,
                ),
                Row::checked(
                    "Automatically fix \"Chandrabindu\" position (In Modern Typing Style)",
                    Action::Toggle(MenuOption::FixChandrabindu),
                    CheckKind::Check(true),
                    None,
                ),
                Row::checked(
                    "Enable Bangla in NumberPad (In Fixed keyboard Layouts)",
                    Action::Toggle(MenuOption::BanglaInNumberPad),
                    CheckKind::Check(true),
                    None,
                ),
            ],
        },
        Row::Separator,
        Row::item(
            "Options...",
            Action::OpenSettings(SettingsPage::General),
            Some("options.png"),
        ),
    ]
}

/// The rows of the "Select ANSI Encoding" submenu.
///
/// No row has a submenu: the third level is the right-click context menu that
/// `WM_MENURBUTTONUP` opens. The check mark follows `state.checked_encoding`; an
/// out-of-range index checks nothing rather than checking the wrong row. A
/// separator and the import row follow the encoding list.
///
/// The encoding rows carry **no** icon on purpose. The original's encoding list
/// is a plain list of labels whose active row is marked with the standard Win32
/// checkmark, so a numbered `[1]`…`[7]` bitmap would put two marks on the same
/// row and read differently from the menu it replaces. The numbered artwork is
/// shown once, on the parent "Select ANSI Encoding" row.
#[must_use]
pub fn encoding_rows(state: &MenuState) -> Vec<Row> {
    let mut rows: Vec<Row> = state
        .encoding_labels()
        .into_iter()
        .enumerate()
        .map(|(index, label)| Row::Item {
            label,
            action: Action::SelectEncoding(index),
            check: Some(CheckKind::Check(index == state.checked_encoding)),
            icon: None,
        })
        .collect();
    rows.push(Row::Separator);
    rows.push(Row::item(
        IMPORT_MAPPING_LABEL,
        Action::ImportMapping,
        Some("context-import.svg"),
    ));
    rows
}

/// The numbered icon the parent "Select ANSI Encoding" row shows.
///
/// It follows the checked encoding, which is what makes the parent row read
/// `[3]` while V3 is active. An imported eighth mapping reuses the seventh icon
/// rather than going blank, and an out-of-range index has the same fallback.
#[must_use]
pub fn active_encoding_icon(index: usize) -> &'static str {
    ENCODING_ICONS
        .get(index)
        .copied()
        .unwrap_or(ENCODING_ICONS[ENCODING_ICONS.len() - 1])
}

/// Where the menu assets live on disk.
#[must_use]
pub fn asset_path(name: &str) -> Option<std::path::PathBuf> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("ui/images/Default/menu")
        .join(name);
    path.exists().then_some(path)
}

/// The icon size the menu should rasterise at for `hwnd`'s DPI.
#[must_use]
pub fn icon_size(hwnd: isize) -> u32 {
    if hwnd == 0 {
        return FALLBACK_ICON_SIZE;
    }
    imp::icon_size(hwnd)
}

/// A menu's icon registry. Kept as a named alias so the signatures read.
type Bitmaps = MenuBitmaps;

/// What a drawn menu row is, for the shared owner-draw handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuRowKind {
    /// A normal command row.
    Item,
    /// A row that opens a child popup and carries the submenu triangle.
    Submenu,
    /// A horizontal rule between groups.
    Separator,
}

/// The per-row data Windows hands back through `dwItemData`.
///
/// The boxes are owned by the menu that inserted them (`ToolsMenu`,
/// `EncodingContextMenu`, or `show_simple_menu`'s local vector), so their
/// pointers stay valid for the whole popup loop and `WM_DRAWITEM` can read them
/// directly.
struct MenuRow {
    label: Vec<u16>,
    check: Option<CheckKind>,
    bitmap: isize,
    icon_size: u32,
    kind: MenuRowKind,
}

/// Owner-draw row data referenced by the native menu's item pointers.
///
/// Each row is boxed so growing the vector never moves a row whose address is
/// already stored in a menu item's `dwItemData`.
#[allow(
    clippy::vec_box,
    reason = "menu items keep pointers to row data while the vector grows"
)]
type MenuRows = Vec<Box<MenuRow>>;

/// Builds one row's draw data and returns the pointer stored in the menu item.
fn push_row(
    rows: &mut MenuRows,
    label: &str,
    check: Option<CheckKind>,
    bitmap: Option<isize>,
    icon_size: u32,
    kind: MenuRowKind,
) -> isize {
    let row = Box::new(MenuRow {
        label: label.encode_utf16().collect(),
        check,
        bitmap: bitmap.unwrap_or(0),
        icon_size,
        kind,
    });
    let pointer = (&*row as *const MenuRow) as isize;
    rows.push(row);
    pointer
}

/// The built Tools menu hierarchy.
///
/// While this value lives, [`ToolsMenu::ansi_menu`] is the handle a
/// `WM_MENURBUTTONUP` compares against, and the bitmaps are alive for Windows to
/// draw. Dropping it destroys the menu first and the bitmaps second.
pub struct ToolsMenu {
    root: isize,
    ansi: isize,
    /// Declared after the handles so it is dropped after them: the menu is
    /// destroyed in `Drop`, then the GDI objects are released.
    bitmaps: Bitmaps,
    /// Owner-draw row data referenced by the menu items' `dwItemData`.
    _rows: MenuRows,
    entries: Vec<(u32, Action, String)>,
    encodings: Vec<String>,
    icon_size: u32,
}

impl ToolsMenu {
    /// Builds the hierarchy for `state`, rasterising icons at `icon_size`.
    ///
    /// Every model row becomes a real `MENUITEMINFOW`; rows with an icon get
    /// `hbmpItem` set in the same `InsertMenuItemW` call. A row whose asset
    /// cannot be read simply keeps no icon.
    pub fn build(state: &MenuState, icon_size: u32) -> Option<Self> {
        let mut bitmaps = Bitmaps::new();
        let mut drawn_rows: MenuRows = Vec::new();
        let mut entries = Vec::new();
        let mut next_id = 1u32;

        let root = imp::create_popup()?;
        let ansi = imp::create_popup()?;

        for row in encoding_rows(state) {
            match row {
                Row::Item {
                    label,
                    action,
                    check,
                    icon,
                } => {
                    let id = match action {
                        Action::SelectEncoding(index) => CMD_ENCODING_BASE
                            .saturating_add(u32::try_from(index).unwrap_or(u32::MAX)),
                        Action::ImportMapping => CMD_IMPORT_MAPPING,
                        _ => continue,
                    };
                    let bitmap = icon.and_then(|name| bitmaps.load_asset(name, icon_size));
                    let data = push_row(
                        &mut drawn_rows,
                        &label,
                        check,
                        bitmap,
                        icon_size,
                        MenuRowKind::Item,
                    );
                    if !imp::insert_item(&ansi, id, &label, check, data) {
                        imp::destroy_menu(&ansi);
                        imp::destroy_menu(&root);
                        return None;
                    }
                    entries.push((id, action, label));
                }
                Row::Separator => {
                    let data = push_row(
                        &mut drawn_rows,
                        "",
                        None,
                        None,
                        icon_size,
                        MenuRowKind::Separator,
                    );
                    if !imp::insert_separator(&ansi, CMD_ANSI_SEPARATOR, data) {
                        imp::destroy_menu(&ansi);
                        imp::destroy_menu(&root);
                        return None;
                    }
                }
                Row::Submenu { .. } => {}
            }
        }

        for row in tools_rows(state) {
            match row {
                Row::Item {
                    label,
                    action,
                    check,
                    icon,
                } => {
                    let id = next_id;
                    next_id = next_id.saturating_add(1);
                    let bitmap = icon.and_then(|name| bitmaps.load_asset(name, icon_size));
                    let data = push_row(
                        &mut drawn_rows,
                        &label,
                        check,
                        bitmap,
                        icon_size,
                        MenuRowKind::Item,
                    );
                    if !imp::insert_item(&root, id, &label, check, data) {
                        imp::destroy_menu(&ansi);
                        imp::destroy_menu(&root);
                        return None;
                    }
                    entries.push((id, action, label));
                }
                Row::Separator => {
                    let id = next_id;
                    next_id = next_id.saturating_add(1);
                    let data = push_row(
                        &mut drawn_rows,
                        "",
                        None,
                        None,
                        icon_size,
                        MenuRowKind::Separator,
                    );
                    if !imp::insert_separator(&root, id, data) {
                        imp::destroy_menu(&ansi);
                        imp::destroy_menu(&root);
                        return None;
                    }
                }
                Row::Submenu { label, icon, rows } => {
                    let submenu = if label == ANSI_SUBMENU_LABEL {
                        ansi
                    } else {
                        match Self::build_submenu(
                            &rows,
                            &mut bitmaps,
                            &mut drawn_rows,
                            &mut entries,
                            &mut next_id,
                            icon_size,
                        ) {
                            Some(handle) => handle,
                            None => {
                                imp::destroy_menu(&ansi);
                                imp::destroy_menu(&root);
                                return None;
                            }
                        }
                    };
                    let bitmap = icon.and_then(|name| bitmaps.load_asset(name, icon_size));
                    let data = push_row(
                        &mut drawn_rows,
                        &label,
                        None,
                        bitmap,
                        icon_size,
                        MenuRowKind::Submenu,
                    );
                    if !imp::insert_submenu(&root, &label, submenu, data) {
                        if submenu != ansi {
                            imp::destroy_menu(&submenu);
                        }
                        imp::destroy_menu(&ansi);
                        imp::destroy_menu(&root);
                        return None;
                    }
                }
            }
        }

        Some(Self {
            root,
            ansi,
            bitmaps,
            _rows: drawn_rows,
            entries,
            encodings: state.encoding_labels(),
            icon_size,
        })
    }

    /// Builds one nested submenu and records its command ids.
    fn build_submenu(
        rows: &[Row],
        bitmaps: &mut Bitmaps,
        drawn_rows: &mut MenuRows,
        entries: &mut Vec<(u32, Action, String)>,
        next_id: &mut u32,
        icon_size: u32,
    ) -> Option<isize> {
        let handle = imp::create_popup()?;
        for row in rows {
            match row {
                Row::Item {
                    label,
                    action,
                    check,
                    icon,
                } => {
                    let id = *next_id;
                    *next_id = next_id.saturating_add(1);
                    let bitmap = icon.and_then(|name| bitmaps.load_asset(name, icon_size));
                    let data = push_row(
                        drawn_rows,
                        label,
                        *check,
                        bitmap,
                        icon_size,
                        MenuRowKind::Item,
                    );
                    if !imp::insert_item(&handle, id, label, *check, data) {
                        imp::destroy_menu(&handle);
                        return None;
                    }
                    entries.push((id, *action, label.clone()));
                }
                Row::Separator => {
                    let id = *next_id;
                    *next_id = next_id.saturating_add(1);
                    let data = push_row(
                        drawn_rows,
                        "",
                        None,
                        None,
                        icon_size,
                        MenuRowKind::Separator,
                    );
                    if !imp::insert_separator(&handle, id, data) {
                        imp::destroy_menu(&handle);
                        return None;
                    }
                }
                Row::Submenu { .. } => {}
            }
        }
        Some(handle)
    }

    /// The root menu handle.
    #[must_use]
    pub fn root(&self) -> isize {
        self.root
    }

    /// The "Select ANSI Encoding" submenu handle.
    ///
    /// This is the handle `WM_MENURBUTTONUP` compares against, so only a right
    /// click inside the encoding menu opens an encoding's context menu.
    #[must_use]
    pub fn ansi_menu(&self) -> isize {
        self.ansi
    }

    /// The encoding row a right click belongs to, if both halves match.
    #[must_use]
    pub fn encoding_at(&self, menu: isize, item: usize) -> Option<(usize, &str)> {
        if menu != self.ansi {
            return None;
        }
        self.encodings.get(item).map(|label| (item, label.as_str()))
    }

    /// The action a command id carries.
    #[must_use]
    pub fn action_of(&self, id: u32) -> Option<(Action, String)> {
        self.entries
            .iter()
            .find(|(entry, _, _)| *entry == id)
            .map(|(_, action, label)| (*action, label.clone()))
    }

    /// The icon size the icons were rasterised at.
    #[must_use]
    pub fn icon_size(&self) -> u32 {
        self.icon_size
    }

    /// The number of GDI bitmaps the menu owns.
    #[must_use]
    pub fn bitmap_count(&self) -> usize {
        self.bitmaps.len()
    }

    /// Every command id the menu defined, for a uniqueness check.
    #[must_use]
    pub fn ids(&self) -> Vec<u32> {
        self.entries.iter().map(|(id, _, _)| *id).collect()
    }

    /// Tracks the root menu at a screen position and returns the choice.
    ///
    /// Blocks exactly like the underlying `TrackPopupMenuEx`. A right click on an
    /// encoding row runs the nested context menu from inside the owner window's
    /// procedure; its result comes back here as the returned [`MenuChoice`].
    pub fn track(&self, hwnd: isize, x: i32, y: i32) -> Option<MenuChoice> {
        let answer = track_with_self(self, hwnd, x, y);
        take_pending().or(answer)
    }
}

impl Drop for ToolsMenu {
    fn drop(&mut self) {
        // `DestroyMenu` on the root destroys the whole hierarchy, submenus
        // included, so the submenu handles must not be destroyed separately.
        imp::destroy_menu(&self.root);
    }
}

/// State of a flat simple menu while it is being tracked.
struct SimpleMenuState {
    root: isize,
    count: usize,
    selectable: Vec<bool>,
}

/// State of the nested encoding context menu while it is being tracked.
struct ContextMenuState {
    root: isize,
    menu: *const EncodingContextMenu,
    index: usize,
    target: String,
}

thread_local! {
    /// The menu whose right click is being handled, for the WndProc.
    ///
    /// It is a pointer into a `ToolsMenu` that this thread keeps alive for the
    /// whole popup loop, and `WM_MENURBUTTONUP` is delivered synchronously inside
    /// that loop, so the reference cannot dangle.
    static ACTIVE: RefCell<Option<*const ToolsMenu>> = const { RefCell::new(None) };
    /// The choice a nested context menu produced, so the outer call can report it.
    static PENDING: RefCell<Option<MenuChoice>> = const { RefCell::new(None) };
    /// The flat native menu a right click belongs to, while one is tracked.
    static SIMPLE_ACTIVE: RefCell<Option<SimpleMenuState>> = const { RefCell::new(None) };
    /// The row a right click chose in that flat menu.
    static SIMPLE_PENDING: RefCell<Option<usize>> = const { RefCell::new(None) };
    /// The nested encoding context menu a right click belongs to.
    static CONTEXT_ACTIVE: RefCell<Option<ContextMenuState>> = const { RefCell::new(None) };
    /// The choice a right click produced inside the nested context menu.
    static CONTEXT_PENDING: RefCell<Option<MenuChoice>> = const { RefCell::new(None) };
}

/// Marks a native popup as active for the Top Bar's mouse-hook handoff.
fn set_native_menu_active(active: bool) {
    #[cfg(feature = "topbar")]
    crate::topbar_transparency::set_native_menu_active(active);
    #[cfg(not(feature = "topbar"))]
    let _ = active;
}

/// Takes the choice a nested context menu produced, if any.
fn take_pending() -> Option<MenuChoice> {
    PENDING.with(|slot| slot.borrow_mut().take())
}

/// Tracks `menu` with itself published for the WndProc, and answers its choice.
fn track_with_self(menu: &ToolsMenu, hwnd: isize, x: i32, y: i32) -> Option<MenuChoice> {
    PENDING.with(|slot| *slot.borrow_mut() = None);
    ACTIVE.with(|slot| *slot.borrow_mut() = Some(menu as *const ToolsMenu));
    set_native_menu_active(true);
    imp::track_menu(hwnd, menu.root(), x, y);
    imp::drain_menu_commands(hwnd);
    set_native_menu_active(false);
    ACTIVE.with(|slot| *slot.borrow_mut() = None);
    PENDING.with(|slot| slot.borrow_mut().take())
}

/// Answers `WM_MENURBUTTONUP` from the owner window's procedure.
///
/// `menu` is the `HMENU` the message names and `item` its zero-based index.
/// Returns `true` when the right click was dispatched or opened an encoding's
/// context menu, and `false` when it landed on a separators/submenu row or a
/// menu this thread is not tracking.
///
/// On an encoding row the outer menu stays open while the context menu is
/// displayed, which is what `TPM_RECURSE` buys; when the context menu closes,
/// `EndMenu` ends the outer menu loop so the caller's `TrackPopupMenuEx`
/// returns at once. On any other command row a right click acts like choosing
/// that row with the left button.
pub fn on_menu_right_button(hwnd: isize, menu: isize, item: usize) -> bool {
    let active = ACTIVE.with(|slot| *slot.borrow());
    let tools = active.filter(|pointer| !pointer.is_null()).map(|pointer| {
        // SAFETY: the menu is alive for the whole popup loop, and
        // `WM_MENURBUTTONUP` is delivered synchronously inside it.
        unsafe { &*pointer }
    });

    if let Some(tools) = tools
        && tools.encoding_at(menu, item).is_some()
    {
        let Some(choice) = show_encoding_context_menu(hwnd, menu, item) else {
            return false;
        };
        PENDING.with(|slot| *slot.borrow_mut() = Some(choice));
        imp::end_menu();
        return true;
    }

    let context_choice = CONTEXT_ACTIVE.with(|slot| {
        let state = slot.borrow();
        let context = state.as_ref()?;
        if context.root != menu {
            return None;
        }
        let id = imp::item_id(menu, item)?;
        // SAFETY: the context menu stays alive until its popup loop returns,
        // and `WM_MENURBUTTONUP` is delivered inside that loop.
        let action = unsafe { &*context.menu }.action_of(id)?;
        Some(MenuChoice {
            action: Action::EncodingAction {
                action,
                index: context.index,
            },
            label: action.label().to_owned(),
            target: Some(context.target.clone()),
        })
    });
    if let Some(choice) = context_choice {
        CONTEXT_PENDING.with(|slot| *slot.borrow_mut() = Some(choice));
        imp::end_menu();
        return true;
    }

    if let Some(tools) = tools
        && let Some(id) = imp::item_id(menu, item)
        && let Some((action, label)) = tools.action_of(id)
    {
        PENDING.with(|slot| {
            *slot.borrow_mut() = Some(MenuChoice {
                action,
                label,
                target: None,
            })
        });
        imp::end_menu();
        return true;
    }

    let simple = SIMPLE_ACTIVE.with(|slot| {
        let state = slot.borrow();
        let state = state.as_ref()?;
        if state.root != menu {
            return None;
        }
        let id = imp::item_id(menu, item)?;
        let index = (id as usize).checked_sub(1)?;
        (index < state.count && state.selectable.get(index).copied().unwrap_or(false))
            .then_some(index)
    });
    if let Some(index) = simple {
        SIMPLE_PENDING.with(|slot| *slot.borrow_mut() = Some(index));
        imp::end_menu();
        return true;
    }
    false
}

/// Answers `WM_MENUCOMMAND` from the owner window's procedure.
///
/// With `MNS_NOTIFYBYPOS` the owner receives this message when a command row is
/// chosen, and `lParam` names the menu the row belongs to while `wParam` is its
/// zero-based position. That is what disambiguates a root row from a submenu
/// row; `TPM_RETURNCMD` only reports the position on Windows.
pub fn on_menu_command(menu: isize, item: usize) -> bool {
    let context = CONTEXT_ACTIVE.with(|slot| {
        let state = slot.borrow();
        let context = state.as_ref()?;
        if context.root != menu {
            return None;
        }
        let id = imp::item_id(menu, item)?;
        // SAFETY: the context menu stays alive until its popup loop returns,
        // and `WM_MENUCOMMAND` is delivered inside that loop.
        let action = unsafe { &*context.menu }.action_of(id)?;
        Some(MenuChoice {
            action: Action::EncodingAction {
                action,
                index: context.index,
            },
            label: action.label().to_owned(),
            target: Some(context.target.clone()),
        })
    });
    if let Some(choice) = context {
        CONTEXT_PENDING.with(|slot| *slot.borrow_mut() = Some(choice));
        return true;
    }

    let simple = SIMPLE_ACTIVE.with(|slot| {
        let state = slot.borrow();
        let state = state.as_ref()?;
        if state.root != menu {
            return None;
        }
        (item < state.count && state.selectable.get(item).copied().unwrap_or(false)).then_some(item)
    });
    if let Some(index) = simple {
        SIMPLE_PENDING.with(|slot| *slot.borrow_mut() = Some(index));
        return true;
    }

    let active = ACTIVE.with(|slot| *slot.borrow());
    let Some(tools) = active.filter(|pointer| !pointer.is_null()).map(|pointer| {
        // SAFETY: the menu is alive for the whole popup loop, and
        // `WM_MENUCOMMAND` is delivered synchronously inside it.
        unsafe { &*pointer }
    }) else {
        return false;
    };
    let Some(id) = imp::item_id(menu, item) else {
        return false;
    };
    let Some((action, label)) = tools.action_of(id) else {
        return false;
    };
    PENDING.with(|slot| {
        *slot.borrow_mut() = Some(MenuChoice {
            action,
            label,
            target: None,
        })
    });
    true
}

/// Answers `WM_MEASUREITEM` from the owner window's procedure.
///
/// Returns `true` when the message described one of this module's owner-drawn
/// menu rows and its size was filled in.
pub fn on_measure_item(lparam: isize) -> bool {
    imp::on_measure_item(lparam)
}

/// Answers `WM_DRAWITEM` from the owner window's procedure.
///
/// Returns `true` when the message described one of this module's owner-drawn
/// menu rows and it was painted.
pub fn on_draw_item(lparam: isize) -> bool {
    imp::on_draw_item(lparam)
}

/// Shows the right-click context menu for one encoding row.
///
/// This is the recursive popup: it is displayed with `TPM_RECURSE` while the
/// encoding menu is still active. It returns the chosen action and the encoding
/// row it applies to, or `None` when the menu was dismissed or the right click
/// did not land on an encoding row.
#[must_use]
pub fn show_encoding_context_menu(hwnd: isize, menu: isize, item: usize) -> Option<MenuChoice> {
    let active = ACTIVE.with(|slot| *slot.borrow())?;
    if active.is_null() {
        return None;
    }
    // SAFETY: the menu is alive for the whole popup loop, and
    // `WM_MENURBUTTONUP` is delivered synchronously inside it.
    let tools = unsafe { &*active };
    let (index, target) = tools.encoding_at(menu, item)?;
    let target = target.to_owned();

    let context = EncodingContextMenu::build(tools.icon_size)?;
    let (x, y) = imp::cursor_position();
    CONTEXT_PENDING.with(|slot| *slot.borrow_mut() = None);
    CONTEXT_ACTIVE.with(|slot| {
        *slot.borrow_mut() = Some(ContextMenuState {
            root: context.root(),
            menu: &raw const context,
            index,
            target: target.clone(),
        });
    });
    imp::track_recursive(hwnd, context.root(), x, y);
    imp::drain_menu_commands(hwnd);
    CONTEXT_ACTIVE.with(|slot| *slot.borrow_mut() = None);
    CONTEXT_PENDING.with(|slot| slot.borrow_mut().take())
}

/// The eight-row encoding context menu.
struct EncodingContextMenu {
    root: isize,
    /// The context menu's icon bitmaps. They are never read: the field exists so
    /// the `HBITMAP`s stay alive while Windows draws the menu, and its `Drop`
    /// deletes them.
    #[allow(
        dead_code,
        reason = "owned for its Drop; keeps the context icons alive"
    )]
    bitmaps: Bitmaps,
    /// Owner-draw row data referenced by the mask's `dwItemData`.
    _rows: MenuRows,
    entries: Vec<(u32, EncodingAction)>,
}

impl EncodingContextMenu {
    fn build(icon_size: u32) -> Option<Self> {
        let root = imp::create_popup()?;
        let mut bitmaps = Bitmaps::new();
        let mut drawn_rows: MenuRows = Vec::new();
        let mut entries = Vec::new();
        for (position, action) in EncodingAction::ALL.into_iter().enumerate() {
            let id = u32::try_from(position + 1).ok()?;
            let bitmap = bitmaps.load_asset(action.asset(), icon_size);
            let data = push_row(
                &mut drawn_rows,
                action.label(),
                None,
                bitmap,
                icon_size,
                MenuRowKind::Item,
            );
            if !imp::insert_item(&root, id, action.label(), None, data) {
                imp::destroy_menu(&root);
                return None;
            }
            entries.push((id, action));
        }
        Some(Self {
            root,
            bitmaps,
            _rows: drawn_rows,
            entries,
        })
    }

    fn root(&self) -> isize {
        self.root
    }

    fn action_of(&self, id: u32) -> Option<EncodingAction> {
        self.entries
            .iter()
            .find(|(entry, _)| *entry == id)
            .map(|(_, action)| *action)
    }
}

impl Drop for EncodingContextMenu {
    fn drop(&mut self) {
        imp::destroy_menu(&self.root);
    }
}

/// The decoded pixels of one icon asset, keyed by asset name and icon size.
///
/// Rasterising an SVG with `resvg` takes tens of milliseconds in a debug
/// build, and every menu open used to redo it for every row. The decoded
/// pixels never change, so they are cached for the life of the process and
/// only the small DIB wrapper is created per menu.
type AssetPixels = HashMap<(String, u32), Option<Arc<IconPixels>>>;

static ASSET_PIXELS: OnceLock<Mutex<AssetPixels>> = OnceLock::new();
static PRELOAD_STARTED: AtomicBool = AtomicBool::new(false);

/// The rasterised pixels of `name` at `size`, loading them once per process.
fn cached_asset_pixels(name: &str, size: u32) -> Option<Arc<IconPixels>> {
    let cache = ASSET_PIXELS.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (name.to_owned(), size);
    if let Ok(map) = cache.lock()
        && let Some(hit) = map.get(&key)
    {
        return hit.clone();
    }
    let loaded = asset_path(name)
        .and_then(|path| IconSource::from_path(path).ok())
        .and_then(|source| crate::icon_loader::load_icon(&source, size))
        .filter(IconPixels::has_visible_pixels)
        .map(Arc::new);
    if let Ok(mut map) = cache.lock() {
        if let Some(existing) = map.get(&key) {
            return existing.clone();
        }
        map.insert(key, loaded.clone());
    }
    loaded
}

/// Warms every menu icon at the system small-icon size on a worker thread.
///
/// The Delphi build keeps its menu bitmaps ready in memory, so its menus open
/// in the same turn as the click. Preloading the decoded icons gives the same
/// first-click latency instead of rasterising SVGs inside the click handler.
pub fn start_asset_preload() {
    if PRELOAD_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name(String::from("menu-icons"))
        .spawn(|| {
            let size = imp::system_icon_size();
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/images/Default/menu");
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str() {
                    let _ = cached_asset_pixels(name, size);
                }
            }
        });
}

impl MenuBitmaps {
    /// Loads `name` from the menu asset folder at `size` pixels.
    ///
    /// A file that cannot be read simply produces no bitmap, so the row keeps the
    /// check column and the menu still opens.
    pub fn load_asset(&mut self, name: &str, size: u32) -> Option<isize> {
        let pixels = cached_asset_pixels(name, size)?;
        self.bitmap_for(&pixels)
    }
}

/// Shows the Tools menu at a screen position and returns what was chosen.
///
/// ```text
/// if let Some(choice) = avro_ui::native_menu::show_tools_menu(hwnd, x, y, &state) {
///     match choice.action {
///         Action::SelectEncoding(index) => select(index),
///         Action::EncodingAction { action, index } => run(action, index),
///         other => dispatch(other),
///     }
/// }
/// ```
///
/// The menu and its icons are released before this returns. `None` means the user
/// dismissed the menu.
#[must_use]
pub fn show_tools_menu(hwnd: isize, x: i32, y: i32, state: &MenuState) -> Option<MenuChoice> {
    if hwnd == 0 {
        return None;
    }
    let menu = ToolsMenu::build(state, icon_size(hwnd))?;
    menu.track(hwnd, x, y)
}

#[cfg(windows)]
mod imp {
    //! The Win32 calls: menu creation, item insertion, owner drawing and tracking.

    use std::cell::RefCell;
    use std::ffi::c_void;

    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, AlphaBlend, BACKGROUND_MODE, BLENDFUNCTION, CreateCompatibleDC,
        CreateFontIndirectW, CreateSolidBrush, DFC_MENU, DFCS_MENUBULLET, DFCS_MENUCHECK,
        DT_CALCRECT, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject,
        DrawFrameControl, DrawTextW, FillRect, GetDC, HBRUSH, HDC, HFONT, HGDIOBJ, ReleaseDC,
        SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    };
    use windows::Win32::UI::Controls::{
        CloseThemeData, DRAWITEMSTRUCT, DrawThemeBackground, HTHEME, MC_BULLETNORMAL,
        MC_CHECKMARKNORMAL, MEASUREITEMSTRUCT, MENU_POPUPCHECK, ODS_SELECTED, ODT_MENU,
        OpenThemeData,
    };
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreatePopupMenu, DestroyMenu, EndMenu, GetCursorPos, GetMenuItemID, GetSystemMetrics,
        HMENU, InsertMenuItemW, MENU_ITEM_STATE, MENU_ITEM_TYPE, MENUINFO, MENUITEMINFOW,
        MFS_CHECKED, MFS_DISABLED, MFS_UNCHECKED, MFT_OWNERDRAW, MIIM_DATA, MIIM_FTYPE, MIIM_ID,
        MIIM_STATE, MIIM_STRING, MIIM_SUBMENU, MIM_STYLE, MNS_NOTIFYBYPOS, MSG, NONCLIENTMETRICSW,
        PM_REMOVE, PeekMessageW, PostMessageW, SM_CXSMICON, SPI_GETNONCLIENTMETRICS,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow, SetMenuInfo,
        SystemParametersInfoW, TPM_LEFTALIGN, TPM_RECURSE, TPM_TOPALIGN, TrackPopupMenuEx,
        WM_MENUCOMMAND, WM_NULL,
    };
    use windows::core::PCWSTR;

    use super::{CheckKind, FALLBACK_ICON_SIZE, MenuRow, MenuRowKind};

    /// An `HMENU` from the crate's raw-handle convention.
    fn menu(handle: isize) -> HMENU {
        HMENU(handle as *mut c_void)
    }

    /// A window from the crate's raw-handle convention.
    fn window(hwnd: isize) -> HWND {
        HWND(hwnd as *mut c_void)
    }

    /// The position that appends a row to the end of a menu.
    const APPEND: u32 = u32::MAX;

    /// The window class the menu theme manager draws check marks for.
    const MENU_CLASS: [u16; 5] = [b'M' as u16, b'E' as u16, b'N' as u16, b'U' as u16, 0];

    /// A GDI colour from its red, green and blue bytes.
    fn rgb(red: u8, green: u8, blue: u8) -> COLORREF {
        COLORREF(u32::from(red) | (u32::from(green) << 8) | (u32::from(blue) << 16))
    }

    /// The brushes the owner-draw rows paint with, created once per thread.
    struct Brushes {
        content_normal: HBRUSH,
        content_hot: HBRUSH,
        gutter_normal: HBRUSH,
        blue: HBRUSH,
        blue_hot: HBRUSH,
        line: HBRUSH,
        black: HBRUSH,
        white: HBRUSH,
    }

    impl Brushes {
        fn new() -> Self {
            let solid = |red, green, blue| {
                // SAFETY: `CreateSolidBrush` takes only the colour.
                unsafe { CreateSolidBrush(rgb(red, green, blue)) }
            };
            Self {
                content_normal: solid(0xF2, 0xF2, 0xF2),
                content_hot: solid(0x91, 0xC9, 0xF7),
                gutter_normal: solid(0xF0, 0xF0, 0xF0),
                blue: solid(0x90, 0xC8, 0xF6),
                blue_hot: solid(0x56, 0xB0, 0xFA),
                line: solid(0xD7, 0xD7, 0xD7),
                black: solid(0x00, 0x00, 0x00),
                white: solid(0xFF, 0xFF, 0xFF),
            }
        }
    }

    impl Drop for Brushes {
        fn drop(&mut self) {
            for brush in [
                self.content_normal,
                self.content_hot,
                self.gutter_normal,
                self.blue,
                self.blue_hot,
                self.line,
                self.black,
                self.white,
            ] {
                // SAFETY: each brush was created by `new` and is deleted once.
                unsafe {
                    let _ = DeleteObject(brush.into());
                }
            }
        }
    }

    /// The menu font, check-mark theme and palette, cached per thread.
    struct MenuLook {
        font: HFONT,
        theme: HTHEME,
        brushes: Brushes,
    }

    impl MenuLook {
        fn load() -> Self {
            let mut metrics = NONCLIENTMETRICSW {
                cbSize: u32::try_from(std::mem::size_of::<NONCLIENTMETRICSW>()).unwrap_or(0),
                ..Default::default()
            };
            // SAFETY: `metrics` is a writable structure with its size set.
            let loaded = unsafe {
                SystemParametersInfoW(
                    SPI_GETNONCLIENTMETRICS,
                    metrics.cbSize,
                    Some((&mut metrics as *mut NONCLIENTMETRICSW).cast()),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                )
            }
            .is_ok();
            let font = if loaded {
                // SAFETY: `metrics.lfMenuFont` was filled by the system.
                unsafe { CreateFontIndirectW(&metrics.lfMenuFont) }
            } else {
                HFONT::default()
            };
            // SAFETY: the class name is NUL-terminated and lives in this crate.
            let theme = unsafe { OpenThemeData(None, PCWSTR(MENU_CLASS.as_ptr())) };
            Self {
                font,
                theme,
                brushes: Brushes::new(),
            }
        }

        /// The drawn width of `text` in the system menu font.
        fn text_width(&self, text: &[u16]) -> i32 {
            if text.is_empty() {
                return 0;
            }
            // SAFETY: `GetDC(None)` returns a screen DC or null.
            let dc = unsafe { GetDC(None) };
            if dc.is_invalid() {
                return 0;
            }
            let old_font = if self.font.is_invalid() {
                HGDIOBJ::default()
            } else {
                // SAFETY: both handles are valid and belong to this thread.
                unsafe { SelectObject(dc, HGDIOBJ::from(self.font)) }
            };
            let mut measured = text.to_vec();
            let mut rect = RECT::default();
            // SAFETY: the text, rectangle and DC are valid for the call.
            let _ = unsafe {
                DrawTextW(
                    dc,
                    &mut measured,
                    &raw mut rect,
                    DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
                )
            };
            if !old_font.is_invalid() {
                // SAFETY: restores the DC's original font.
                unsafe {
                    let _ = SelectObject(dc, old_font);
                }
            }
            // SAFETY: releases the DC acquired above.
            let _ = unsafe { ReleaseDC(None, dc) };
            rect.right - rect.left
        }

        /// Paints the check mark or radio bullet centred in `rect`.
        fn glyph(&self, dc: HDC, rect: &RECT, radio: bool) {
            if self.theme.0 != 0 {
                let state = if radio {
                    MC_BULLETNORMAL.0
                } else {
                    MC_CHECKMARKNORMAL.0
                };
                // SAFETY: `dc`, `theme` and `rect` are valid for the call.
                let _ = unsafe {
                    DrawThemeBackground(self.theme, dc, MENU_POPUPCHECK.0, state, rect, None)
                };
            } else {
                let mut fallback = *rect;
                let state = if radio {
                    DFCS_MENUBULLET
                } else {
                    DFCS_MENUCHECK
                };
                // SAFETY: `dc` and `fallback` are valid for the call.
                let _ = unsafe { DrawFrameControl(dc, &mut fallback, DFC_MENU, state) };
            }
        }
    }

    impl Drop for MenuLook {
        fn drop(&mut self) {
            // SAFETY: the theme was opened by `load` and is closed once.
            if self.theme.0 != 0 {
                let _ = unsafe { CloseThemeData(self.theme) };
            }
            // SAFETY: the font was created by `load` and is deleted once.
            if !self.font.is_invalid() {
                let _ = unsafe { DeleteObject(HGDIOBJ::from(self.font)) };
            }
        }
    }

    thread_local! {
        static LOOK: RefCell<Option<MenuLook>> = const { RefCell::new(None) };
    }

    /// Runs `f` with this thread's menu look, loading it on first use.
    fn with_look<R>(f: impl FnOnce(&MenuLook) -> R) -> R {
        LOOK.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_none() {
                *slot = Some(MenuLook::load());
            }
            match slot.as_ref() {
                Some(look) => f(look),
                None => unreachable!("the look was just loaded"),
            }
        })
    }

    /// `CreatePopupMenu`, with `MNS_NOTIFYBYPOS` so right clicks reach the
    /// owner as `WM_MENURBUTTONUP` instead of being handled by the system.
    pub(super) fn create_popup() -> Option<isize> {
        // SAFETY: `CreatePopupMenu` takes no arguments.
        let handle = unsafe { CreatePopupMenu() }.ok()?;
        let info = MENUINFO {
            cbSize: u32::try_from(std::mem::size_of::<MENUINFO>()).unwrap_or(0),
            fMask: MIM_STYLE,
            dwStyle: MNS_NOTIFYBYPOS,
            ..Default::default()
        };
        // SAFETY: `handle` is live and `info` is complete for this call.
        if unsafe { SetMenuInfo(handle, &raw const info) }.is_err() {
            // SAFETY: the handle was created just above and is not used again.
            let _ = unsafe { DestroyMenu(handle) };
            return None;
        }
        Some(handle.0 as isize)
    }

    /// `DestroyMenu`, ignoring an already-invalid handle.
    pub(super) fn destroy_menu(handle: &isize) {
        if *handle != 0 {
            // SAFETY: `handle` was created by this module and is destroyed once.
            unsafe {
                let _ = DestroyMenu(menu(*handle));
            }
        }
    }

    /// The system small-icon size, without a window's DPI scaling.
    pub(super) fn system_icon_size() -> u32 {
        // SAFETY: `SM_CXSMICON` takes no other arguments.
        let base = unsafe { GetSystemMetrics(SM_CXSMICON) };
        u32::try_from(base).unwrap_or(FALLBACK_ICON_SIZE).max(8)
    }

    /// The small-icon size for a window's DPI.
    pub(super) fn icon_size(hwnd: isize) -> u32 {
        // SAFETY: `SM_CXSMICON` takes no other arguments.
        let base = unsafe { GetSystemMetrics(SM_CXSMICON) };
        let base = u32::try_from(base).unwrap_or(FALLBACK_ICON_SIZE).max(8);
        // SAFETY: `hwnd` is a live window while a menu is being built for it.
        let dpi = unsafe { GetDpiForWindow(window(hwnd)) };
        if dpi == 0 {
            return base;
        }
        let scaled = (u64::from(base) * u64::from(dpi) + 48) / 96;
        u32::try_from(scaled).unwrap_or(base).clamp(8, 64)
    }

    /// Inserts one owner-drawn command row.
    pub(super) fn insert_item(
        handle: &isize,
        id: u32,
        label: &str,
        check: Option<CheckKind>,
        data: isize,
    ) -> bool {
        let checked = matches!(
            check,
            Some(CheckKind::Check(true)) | Some(CheckKind::Radio(true))
        );
        let mut text: Vec<u16> = label.encode_utf16().collect();
        let length = u32::try_from(text.len()).unwrap_or(0);
        text.push(0);
        let info = MENUITEMINFOW {
            cbSize: u32::try_from(std::mem::size_of::<MENUITEMINFOW>()).unwrap_or(0),
            fMask: MIIM_STRING | MIIM_ID | MIIM_FTYPE | MIIM_STATE | MIIM_DATA,
            fType: MENU_ITEM_TYPE(MFT_OWNERDRAW.0),
            fState: MENU_ITEM_STATE(if checked {
                MFS_CHECKED.0
            } else {
                MFS_UNCHECKED.0
            }),
            wID: id,
            dwTypeData: windows::core::PWSTR(text.as_mut_ptr()),
            cch: length,
            dwItemData: data as usize,
            ..Default::default()
        };
        // SAFETY: `info` and its text buffer are alive for the call.
        unsafe { InsertMenuItemW(menu(*handle), APPEND, true, &raw const info) }.is_ok()
    }

    /// Inserts a disabled owner-drawn row that the painter draws as a separator.
    pub(super) fn insert_separator(handle: &isize, id: u32, data: isize) -> bool {
        let info = MENUITEMINFOW {
            cbSize: u32::try_from(std::mem::size_of::<MENUITEMINFOW>()).unwrap_or(0),
            fMask: MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_DATA,
            fType: MENU_ITEM_TYPE(MFT_OWNERDRAW.0),
            fState: MENU_ITEM_STATE(MFS_DISABLED.0),
            wID: id,
            dwItemData: data as usize,
            ..Default::default()
        };
        // SAFETY: `info` is a complete structure and the menu is live.
        unsafe { InsertMenuItemW(menu(*handle), APPEND, true, &raw const info) }.is_ok()
    }

    /// Inserts an owner-drawn row that opens a submenu.
    pub(super) fn insert_submenu(handle: &isize, label: &str, submenu: isize, data: isize) -> bool {
        let mut text: Vec<u16> = label.encode_utf16().collect();
        let length = u32::try_from(text.len()).unwrap_or(0);
        text.push(0);
        let info = MENUITEMINFOW {
            cbSize: u32::try_from(std::mem::size_of::<MENUITEMINFOW>()).unwrap_or(0),
            fMask: MIIM_STRING | MIIM_SUBMENU | MIIM_FTYPE | MIIM_DATA,
            fType: MENU_ITEM_TYPE(MFT_OWNERDRAW.0),
            hSubMenu: menu(submenu),
            dwTypeData: windows::core::PWSTR(text.as_mut_ptr()),
            cch: length,
            dwItemData: data as usize,
            ..Default::default()
        };
        // SAFETY: `info` and its text buffer are alive for the call.
        unsafe { InsertMenuItemW(menu(*handle), APPEND, true, &raw const info) }.is_ok()
    }

    /// Answers `WM_MEASUREITEM` for an owner-drawn menu row.
    pub(super) fn on_measure_item(lparam: isize) -> bool {
        if lparam == 0 {
            return false;
        }
        // SAFETY: Windows passes a valid MEASUREITEMSTRUCT for WM_MEASUREITEM.
        let item = unsafe { &mut *(lparam as *mut MEASUREITEMSTRUCT) };
        if item.CtlType != ODT_MENU || item.itemData == 0 {
            return false;
        }
        // SAFETY: `itemData` points at the boxed row kept alive by the menu.
        let row = unsafe { &*(item.itemData as *const MenuRow) };
        let height = match row.kind {
            MenuRowKind::Separator => 6,
            _ => 22,
        };
        let width = match row.kind {
            MenuRowKind::Separator => 0,
            _ => with_look(|look| look.text_width(&row.label) + 42).max(0),
        };
        item.itemWidth = u32::try_from(width).unwrap_or(0);
        item.itemHeight = u32::try_from(height).unwrap_or(0);
        true
    }

    /// Answers `WM_DRAWITEM` for an owner-drawn menu row.
    pub(super) fn on_draw_item(lparam: isize) -> bool {
        if lparam == 0 {
            return false;
        }
        // SAFETY: Windows passes a valid DRAWITEMSTRUCT for WM_DRAWITEM.
        let item = unsafe { &*(lparam as *const DRAWITEMSTRUCT) };
        if item.CtlType != ODT_MENU || item.itemData == 0 {
            return false;
        }
        // SAFETY: `itemData` points at the boxed row kept alive by the menu.
        let row = unsafe { &*(item.itemData as *const MenuRow) };
        with_look(|look| draw_row(look, item, row));
        true
    }

    /// Fills one rectangle with a solid brush.
    fn fill(dc: HDC, left: i32, top: i32, right: i32, bottom: i32, brush: HBRUSH) {
        if right <= left || bottom <= top {
            return;
        }
        let rect = RECT {
            left,
            top,
            right,
            bottom,
        };
        // SAFETY: `dc` is valid and `rect` outlives the call.
        let _ = unsafe { FillRect(dc, &raw const rect, brush) };
    }

    /// Paints one menu row, matching the classic Avro Keyboard popup look.
    fn draw_row(look: &MenuLook, item: &DRAWITEMSTRUCT, row: &MenuRow) {
        let dc = item.hDC;
        if dc.is_invalid() {
            return;
        }
        let rc = item.rcItem;
        let selected = (item.itemState.0 & ODS_SELECTED.0) != 0;
        let brushes = &look.brushes;
        let gutter_right = rc.left + 28;
        if row.kind == MenuRowKind::Separator {
            fill(
                dc,
                rc.left,
                rc.top,
                gutter_right,
                rc.bottom,
                brushes.gutter_normal,
            );
            fill(
                dc,
                gutter_right,
                rc.top,
                rc.right,
                rc.bottom,
                brushes.content_normal,
            );
            fill(
                dc,
                rc.left + 29,
                rc.top + 2,
                rc.right,
                rc.top + 3,
                brushes.line,
            );
            return;
        }
        let gutter = if selected {
            brushes.blue
        } else {
            brushes.gutter_normal
        };
        fill(dc, rc.left, rc.top, gutter_right, rc.bottom, gutter);
        let content = if selected {
            brushes.content_hot
        } else {
            brushes.content_normal
        };
        fill(dc, gutter_right, rc.top, rc.right, rc.bottom, content);
        let checked = matches!(
            row.check,
            Some(CheckKind::Check(true)) | Some(CheckKind::Radio(true))
        );
        if checked {
            let tile = RECT {
                left: rc.left,
                top: rc.top,
                right: rc.left + 22,
                bottom: rc.top + 22,
            };
            let tile_brush = if selected {
                brushes.blue_hot
            } else {
                brushes.blue
            };
            fill(dc, tile.left, tile.top, tile.right, tile.bottom, tile_brush);
            let radio = matches!(row.check, Some(CheckKind::Radio(_)));
            look.glyph(dc, &tile, radio);
        }
        if row.bitmap != 0 {
            draw_icon(dc, row.bitmap, row.icon_size, rc.left, rc.top);
        }
        draw_label(look, dc, row, rc);
        if row.kind == MenuRowKind::Submenu {
            draw_arrow(brushes, dc, rc, selected);
        }
    }

    /// Blends one premultiplied icon bitmap over the row's gutter.
    fn draw_icon(dc: HDC, bitmap: isize, size: u32, left: i32, top: i32) {
        let edge = i32::try_from(size).unwrap_or(16);
        if edge <= 0 {
            return;
        }
        // SAFETY: `dc` is a live device context.
        let memory = unsafe { CreateCompatibleDC(Some(dc)) };
        if memory.is_invalid() {
            return;
        }
        // SAFETY: `bitmap` is a live DIB owned by the menu's bitmaps.
        let old = unsafe { SelectObject(memory, HGDIOBJ(bitmap as *mut c_void)) };
        let offset = ((22 - edge) / 2).max(0);
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: both DCs are valid and the DIB matches the requested size.
        let _ = unsafe {
            AlphaBlend(
                dc,
                left + offset,
                top + offset,
                edge,
                edge,
                memory,
                0,
                0,
                edge,
                edge,
                blend,
            )
        };
        // SAFETY: restores the memory DC's original bitmap.
        unsafe {
            let _ = SelectObject(memory, old);
        }
        // SAFETY: the memory DC was created above.
        let _ = unsafe { DeleteDC(memory) };
    }

    /// Draws the row's caption in the system menu font.
    fn draw_label(look: &MenuLook, dc: HDC, row: &MenuRow, rc: RECT) {
        if row.label.is_empty() {
            return;
        }
        let mut rect = RECT {
            left: rc.left + 31,
            top: rc.top,
            right: if row.kind == MenuRowKind::Submenu {
                rc.right - 13
            } else {
                rc.right - 4
            },
            bottom: rc.bottom,
        };
        let mut text = row.label.clone();
        let old_font = if look.font.is_invalid() {
            HGDIOBJ::default()
        } else {
            // SAFETY: both handles are valid.
            unsafe { SelectObject(dc, HGDIOBJ::from(look.font)) }
        };
        // SAFETY: `dc` is valid; restores are saved below.
        let old_bk = unsafe { SetBkMode(dc, TRANSPARENT) };
        // SAFETY: `dc` is valid.
        let old_color = unsafe { SetTextColor(dc, COLORREF(0)) };
        // SAFETY: the text slice, rectangle and DC are valid for the call.
        let _ = unsafe {
            DrawTextW(
                dc,
                &mut text,
                &mut rect,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            )
        };
        // SAFETY: `dc` is valid.
        let _ = unsafe { SetTextColor(dc, old_color) };
        // SAFETY: `old_bk` came from `SetBkMode`.
        let _ = unsafe {
            SetBkMode(
                dc,
                BACKGROUND_MODE(u32::try_from(old_bk).unwrap_or(TRANSPARENT.0)),
            )
        };
        if !old_font.is_invalid() {
            // SAFETY: restores the DC's original font.
            unsafe {
                let _ = SelectObject(dc, old_font);
            }
        }
    }

    /// Draws the solid cascading arrow on a submenu row.
    fn draw_arrow(brushes: &Brushes, dc: HDC, rc: RECT, selected: bool) {
        let brush = if selected {
            brushes.white
        } else {
            brushes.black
        };
        let x = rc.right - 11;
        let y = rc.top + 6;
        for (offset, width) in [1, 2, 3, 4, 3, 2, 1].into_iter().enumerate() {
            let top = y + i32::try_from(offset).unwrap_or(0);
            fill(dc, x, top, x + width, top + 1, brush);
        }
    }

    /// The command id of a menu position, if it carries one.
    pub(super) fn item_id(handle: isize, item: usize) -> Option<u32> {
        let Ok(position) = i32::try_from(item) else {
            return None;
        };
        // SAFETY: `handle` is a live `HMENU` for this call.
        let id = unsafe { GetMenuItemID(menu(handle), position) };
        (id != 0 && id != u32::MAX).then_some(id)
    }

    /// The pointer's screen position.
    pub(super) fn cursor_position() -> (i32, i32) {
        let mut point = POINT::default();
        // SAFETY: `point` is a writable out-structure.
        let _ = unsafe { GetCursorPos(&mut point) };
        (point.x, point.y)
    }

    /// The root menu's flags.
    ///
    /// `TPM_RIGHTBUTTON` is deliberately **absent**. With it, a right click on a
    /// row selects that row like a left click and the owner never receives
    /// `WM_MENURBUTTONUP`, which is exactly the message the encoding context menu
    /// depends on. Measured on Windows 10 19045: `TPM_RIGHTBUTTON` produced no
    /// message at all and closed the menu with the row's own id.
    ///
    /// `TPM_RETURNCMD` is deliberately **absent** as well. Together with
    /// `MNS_NOTIFYBYPOS` it made `TrackPopupMenuEx` return only the zero-based
    /// item position (measured on Windows 10 19045) without the `HMENU` that
    /// says which submenu the row belongs to. `WM_MENUCOMMAND` carries both.
    ///
    /// `TPM_RECURSE` is harmless here and kept so the root call is the same code
    /// path as the nested one; the probe showed it makes no difference on the
    /// outer call.
    const ROOT_FLAGS: u32 = TPM_LEFTALIGN.0 | TPM_TOPALIGN.0 | TPM_RECURSE.0;

    /// The nested context menu's flags.
    ///
    /// `TPM_RECURSE` is **mandatory** here: without it the call fails at once
    /// with `ERROR_POPUP_ALREADY_ACTIVE` (1446) and nothing is displayed, because
    /// the encoding menu is still active.
    const NESTED_FLAGS: u32 = TPM_LEFTALIGN.0 | TPM_TOPALIGN.0 | TPM_RECURSE.0;

    /// Shows a menu with `flags`; the chosen row arrives as `WM_MENUCOMMAND`.
    fn track(hwnd: isize, handle: &isize, x: i32, y: i32, flags: u32) {
        // SAFETY: releasing capture has no precondition; a held capture would
        // leave the clicked Top Bar button in its pressed state during the menu.
        let _ = unsafe { ReleaseCapture() };
        // SAFETY: the window and menu handles are live values.
        let _ = unsafe { TrackPopupMenuEx(menu(*handle), flags, x, y, window(hwnd), None) };
        // SAFETY: as above; the popup must not retain the mouse capture after it
        // has closed, even if the menu loop itself left one behind.
        let _ = unsafe { ReleaseCapture() };
    }

    /// Shows the root Tools menu.
    pub(super) fn track_menu(hwnd: isize, handle: isize, x: i32, y: i32) {
        // SAFETY: the window belongs to the caller and is live.
        unsafe {
            let _ = SetForegroundWindow(window(hwnd));
        }
        track(hwnd, &handle, x, y, ROOT_FLAGS);
        // SAFETY: posting a harmless message so the menu loop finishes cleanly.
        unsafe {
            let _ = PostMessageW(Some(window(hwnd)), WM_NULL, WPARAM(0), LPARAM(0));
        }
    }

    /// Shows the nested context menu with `TPM_RECURSE`.
    ///
    /// Called from inside the owner's `WM_MENURBUTTONUP` handler, which is the
    /// only place a second `TrackPopupMenuEx` may run while a menu is active.
    pub(super) fn track_recursive(hwnd: isize, handle: isize, x: i32, y: i32) {
        track(hwnd, &handle, x, y, NESTED_FLAGS);
    }

    /// Removes and answers any posted `WM_MENUCOMMAND` for this window.
    ///
    /// Windows posts the selected row's `WM_MENUCOMMAND` to the owner instead
    /// of dispatching it inside `TrackPopupMenuEx`, so without this the menu
    /// metadata would be gone by the time the event loop delivers it.
    pub(super) fn drain_menu_commands(hwnd: isize) {
        let mut message = MSG::default();
        loop {
            // SAFETY: `message` is a valid out-pointer and the window is live.
            let found = unsafe {
                PeekMessageW(
                    &mut message,
                    Some(window(hwnd)),
                    WM_MENUCOMMAND,
                    WM_MENUCOMMAND,
                    PM_REMOVE,
                )
            };
            if !found.as_bool() {
                break;
            }
            let _ = super::on_menu_command(message.lParam.0, message.wParam.0);
        }
    }

    /// Ends the calling thread's active menu, dismissing the parent popup.
    pub(super) fn end_menu() {
        // SAFETY: a menu is active on this thread by construction.
        unsafe {
            let _ = EndMenu();
        }
    }
}

#[cfg(not(windows))]
mod imp {
    //! There is no `HMENU` off Windows: the menu reports nothing to track.

    pub(super) fn create_popup() -> Option<isize> {
        None
    }

    pub(super) fn destroy_menu(_handle: &isize) {}

    pub(super) fn system_icon_size() -> u32 {
        super::FALLBACK_ICON_SIZE
    }

    pub(super) fn icon_size(_hwnd: isize) -> u32 {
        super::FALLBACK_ICON_SIZE
    }

    pub(super) fn insert_item(
        _handle: &isize,
        _id: u32,
        _label: &str,
        _check: Option<super::CheckKind>,
        _data: isize,
    ) -> bool {
        false
    }

    pub(super) fn insert_separator(_handle: &isize, _id: u32, _data: isize) -> bool {
        false
    }

    pub(super) fn insert_submenu(
        _handle: &isize,
        _label: &str,
        _submenu: isize,
        _data: isize,
    ) -> bool {
        false
    }

    pub(super) fn on_measure_item(_lparam: isize) -> bool {
        false
    }

    pub(super) fn on_draw_item(_lparam: isize) -> bool {
        false
    }

    pub(super) fn item_id(_handle: isize, _item: usize) -> Option<u32> {
        None
    }

    pub(super) fn cursor_position() -> (i32, i32) {
        (0, 0)
    }

    pub(super) fn track_menu(_hwnd: isize, _handle: isize, _x: i32, _y: i32) {}

    pub(super) fn track_recursive(_hwnd: isize, _handle: isize, _x: i32, _y: i32) {}

    pub(super) fn drain_menu_commands(_hwnd: isize) {}

    pub(super) fn end_menu() {}
}

/// Returns the current cursor position in screen coordinates.
#[must_use]
pub fn cursor_position() -> (i32, i32) {
    #[cfg(windows)]
    {
        imp::cursor_position()
    }
    #[cfg(not(windows))]
    {
        (0, 0)
    }
}

/// One row of a simple flat native menu: its caption and optional icon asset.
///
/// A caption of `"-"` inserts a separator; separator rows keep their index in
/// the slice but can never be returned as the chosen row.
pub type SimpleMenuEntry<'a> = (&'a str, Option<&'a str>);

/// Shows a simple flat native menu with the given rows and returns the chosen
/// row index, or `None` when the user dismissed it.
#[must_use]
pub fn show_simple_menu(
    hwnd: isize,
    x: i32,
    y: i32,
    entries: &[SimpleMenuEntry<'_>],
) -> Option<usize> {
    if hwnd == 0 || entries.is_empty() {
        return None;
    }
    #[cfg(windows)]
    {
        let menu = imp::create_popup()?;
        let size = icon_size(hwnd);
        let mut bitmaps = Bitmaps::new();
        let mut drawn_rows: MenuRows = Vec::new();
        let mut selectable = Vec::with_capacity(entries.len());
        for (index, (label, icon)) in entries.iter().enumerate() {
            let id = (index as u32) + 1;
            if *label == "-" {
                selectable.push(false);
                let data = push_row(
                    &mut drawn_rows,
                    "",
                    None,
                    None,
                    size,
                    MenuRowKind::Separator,
                );
                if !imp::insert_separator(&menu, id, data) {
                    imp::destroy_menu(&menu);
                    return None;
                }
                continue;
            }
            selectable.push(true);
            let bitmap = icon.and_then(|name| bitmaps.load_asset(name, size));
            let data = push_row(
                &mut drawn_rows,
                label,
                None,
                bitmap,
                size,
                MenuRowKind::Item,
            );
            if !imp::insert_item(&menu, id, label, None, data) {
                imp::destroy_menu(&menu);
                return None;
            }
        }
        SIMPLE_PENDING.with(|slot| *slot.borrow_mut() = None);
        SIMPLE_ACTIVE.with(|slot| {
            *slot.borrow_mut() = Some(SimpleMenuState {
                root: menu,
                count: entries.len(),
                selectable,
            });
        });
        set_native_menu_active(true);
        imp::track_menu(hwnd, menu, x, y);
        imp::drain_menu_commands(hwnd);
        set_native_menu_active(false);
        SIMPLE_ACTIVE.with(|slot| *slot.borrow_mut() = None);
        imp::destroy_menu(&menu);
        SIMPLE_PENDING.with(|slot| slot.borrow_mut().take())
    }
    #[cfg(not(windows))]
    {
        let _ = (x, y, entries);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_root_menu_has_the_original_order() {
        let rows = tools_rows(&MenuState::default());
        let labels: Vec<&str> = rows
            .iter()
            .filter_map(|row| match row {
                Row::Item { label, .. } | Row::Submenu { label, .. } => Some(label.as_str()),
                Row::Separator => None,
            })
            .collect();
        assert_eq!(
            labels,
            [
                "Output as Unicode",
                "Output as ANSI",
                "Select ANSI Encoding",
                "Ignore Caps Lock for Bangla typing",
                "Avro Text Converter",
                "Keyboard Layout Editor",
                "Skin Designer",
                "Spell checker...",
                "Avro Phonetic Options",
                "Fixed Keyboard Layout Options",
                "Options...",
            ]
        );
    }

    #[test]
    fn the_output_rows_are_one_radio_pair() {
        let rows = tools_rows(&MenuState::default());
        let output: Vec<CheckKind> = rows
            .iter()
            .filter_map(|row| match row {
                Row::Item { label, check, .. } if label.starts_with("Output as") => *check,
                _ => None,
            })
            .collect();
        assert_eq!(output, [CheckKind::Radio(true), CheckKind::Radio(false)]);

        let ansi = MenuState {
            output_unicode: false,
            ..MenuState::default()
        };
        let rows = tools_rows(&ansi);
        let checked: Vec<CheckKind> = rows
            .iter()
            .filter_map(|row| match row {
                Row::Item { label, check, .. } if label.starts_with("Output as") => *check,
                _ => None,
            })
            .collect();
        assert_eq!(checked, [CheckKind::Radio(false), CheckKind::Radio(true)]);
    }

    #[test]
    fn every_encoding_row_has_a_check_and_no_submenu() {
        let state = MenuState::default();
        let labels = state.encoding_labels();
        let rows = encoding_rows(&state);
        assert_eq!(rows.len(), labels.len() + 2);
        for (index, row) in rows.iter().take(labels.len()).enumerate() {
            match row {
                Row::Item {
                    label,
                    action,
                    check,
                    icon,
                } => {
                    assert_eq!(*action, Action::SelectEncoding(index));
                    assert_eq!(*check, Some(CheckKind::Check(index == 2)));
                    // The active row is marked by the standard Win32 checkmark
                    // only; a numbered bitmap here would double-mark the row.
                    assert_eq!(*icon, None, "encoding row {index} must have no icon");
                    assert!(!label.is_empty());
                }
                Row::Separator | Row::Submenu { .. } => {
                    panic!("encoding row {index} must be a plain item, not a submenu");
                }
            }
        }
        assert_eq!(rows[labels.len()], Row::Separator);
        match &rows[labels.len() + 1] {
            Row::Item {
                label,
                action,
                check,
                icon,
            } => {
                assert_eq!(label, IMPORT_MAPPING_LABEL);
                assert_eq!(*action, Action::ImportMapping);
                assert_eq!(*check, None);
                assert_eq!(*icon, Some("context-import.svg"));
            }
            Row::Separator | Row::Submenu { .. } => {
                panic!("the final encoding submenu row must be the import item");
            }
        }
        assert!(rows.iter().all(|row| !matches!(row, Row::Submenu { .. })));
    }

    #[test]
    fn the_encoding_submenu_ends_with_a_separator_and_import() {
        let rows = encoding_rows(&MenuState::default());
        let mut reversed = rows.iter().rev();
        match reversed.next().expect("the import row exists") {
            Row::Item {
                label,
                action: Action::ImportMapping,
                icon: Some("context-import.svg"),
                ..
            } if label == IMPORT_MAPPING_LABEL => {}
            other => panic!("the final row must be the import item, got {other:?}"),
        }
        assert_eq!(reversed.next(), Some(&Row::Separator));
        assert!(
            asset_path("context-import.svg").is_some(),
            "the import row icon exists"
        );
    }

    #[test]
    fn the_parent_encoding_row_shows_the_active_encodings_icon() {
        // The parent "Select ANSI Encoding" row carries the numbered artwork of
        // whichever encoding is checked, so the closed menu names the active one.
        for (checked, expected) in ENCODING_ICONS.iter().enumerate() {
            let state = MenuState {
                checked_encoding: checked,
                ..MenuState::default()
            };
            let parent = tools_rows(&state)
                .into_iter()
                .find_map(|row| match row {
                    Row::Submenu { label, icon, .. } if label == ANSI_SUBMENU_LABEL => Some(icon),
                    _ => None,
                })
                .expect("the encoding submenu row exists");
            assert_eq!(
                parent,
                Some(*expected),
                "checked encoding {checked} is shown on the parent row"
            );
        }
    }

    #[test]
    fn the_checked_encoding_follows_the_state() {
        let state = MenuState {
            checked_encoding: 4,
            ..MenuState::default()
        };
        let checked: Vec<usize> = encoding_rows(&state)
            .iter()
            .enumerate()
            .filter_map(|(index, row)| match row {
                Row::Item {
                    check: Some(CheckKind::Check(true)),
                    ..
                } => Some(index),
                _ => None,
            })
            .collect();
        assert_eq!(checked, [4]);
        assert_eq!(
            state.checked_label().as_deref(),
            Some("V5 (SRV & Samit & TopType)")
        );
    }

    #[test]
    fn an_imported_encoding_is_listed_and_reuses_the_last_icon() {
        let state = MenuState {
            encodings: (1..=9).map(|n| format!("V{n}")).collect(),
            checked_encoding: 8,
            ..MenuState::default()
        };
        let rows = encoding_rows(&state);
        assert_eq!(rows.len(), 11);
        assert_eq!(
            state.checked_label().as_deref(),
            Some("V9"),
            "an imported mapping stays selectable"
        );
        // None of the nine rows carries an icon, the imported one included.
        assert!(
            rows.iter()
                .take(9)
                .all(|row| matches!(row, Row::Item { icon: None, .. })),
            "imported encoding rows stay icon-free"
        );
        // The ninth row reuses the seventh icon rather than going blank.
        assert_eq!(
            active_encoding_icon(8),
            ENCODING_ICONS[ENCODING_ICONS.len() - 1]
        );
    }

    #[test]
    fn an_out_of_range_checked_encoding_checks_nothing() {
        let state = MenuState {
            checked_encoding: 99,
            ..MenuState::default()
        };
        assert!(state.checked_label().is_none());
        for row in encoding_rows(&state) {
            if let Row::Item {
                action: Action::SelectEncoding(_),
                check,
                ..
            } = row
            {
                assert_eq!(check, Some(CheckKind::Check(false)));
            }
        }
    }

    #[test]
    fn the_encoding_submenu_is_the_only_submenu_of_encodings() {
        let state = MenuState::default();
        let rows = tools_rows(&state);
        let submenu = rows
            .iter()
            .find_map(|row| match row {
                Row::Submenu { label, rows, .. } if label == ANSI_SUBMENU_LABEL => Some(rows),
                _ => None,
            })
            .expect("the encoding submenu exists");
        assert_eq!(submenu.len(), state.encoding_labels().len() + 2);
        assert!(
            submenu
                .iter()
                .all(|row| !matches!(row, Row::Submenu { .. })),
            "an encoding row must not carry MIIM_SUBMENU"
        );
    }

    #[test]
    fn the_encoding_context_menu_has_the_seven_actions_in_order() {
        let labels: Vec<&str> = EncodingAction::ALL.iter().map(|a| a.label()).collect();
        assert_eq!(
            labels,
            [
                "Edit",
                "Export",
                "Locate",
                "Check For Update",
                "Read Description",
                "Set Direct Shortcut",
                "Delete",
            ]
        );
        for position in 0..7 {
            assert_eq!(
                EncodingAction::at(position),
                Some(EncodingAction::ALL[position])
            );
        }
        assert_eq!(EncodingAction::at(7), None);
    }

    #[test]
    fn every_context_action_has_an_icon_asset() {
        for action in EncodingAction::ALL {
            assert_eq!(
                EncodingAction::at(action as usize).map(|a| a.asset()),
                Some(action.asset())
            );
            assert!(
                asset_path(action.asset()).is_some(),
                "{} has an icon",
                action.label()
            );
        }
    }

    #[test]
    fn a_context_choice_dispatches_with_its_action_label() {
        let choice = MenuChoice {
            action: Action::EncodingAction {
                action: EncodingAction::Locate,
                index: 3,
            },
            label: String::from("Locate"),
            target: Some(String::from("V4 (Perfect Typist)")),
        };
        assert!(choice.is_encoding_action());
        assert_eq!(choice.dispatch_label(), "Locate");
        assert_eq!(choice.target.as_deref(), Some("V4 (Perfect Typist)"));
    }

    #[test]
    fn a_tools_choice_dispatches_with_its_caption() {
        let choice = MenuChoice {
            action: Action::SelectEncoding(2),
            label: String::from("V3 (STM & Soumili)"),
            target: None,
        };
        assert!(!choice.is_encoding_action());
        assert_eq!(choice.dispatch_label(), "V3 (STM & Soumili)");
    }

    #[test]
    fn the_phonetic_submenu_dispatches_with_the_shell_captions() {
        let rows = tools_rows(&MenuState::default());
        let labels: Vec<&str> = rows
            .iter()
            .find_map(|row| match row {
                Row::Submenu { label, rows, .. } if label == "Avro Phonetic Options" => Some(rows),
                _ => None,
            })
            .expect("the phonetic submenu exists")
            .iter()
            .filter_map(|row| match row {
                Row::Item {
                    action: Action::Toggle(option),
                    ..
                } => Some(option.dispatch_label()),
                _ => None,
            })
            .collect();
        assert_eq!(
            labels,
            [
                "Show Preview Window",
                "Dictionary mode",
                "Character mode",
                "Classic phonetic",
                "Use Tab for suggestions",
                "Remember my choice",
                "Pipe key types Dot",
                "Jo+Nukta with Shift+J",
                "Enable Auto Correct",
            ]
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_menu_builds_with_icons_and_releases_them() {
        let state = MenuState::default();
        let menu = ToolsMenu::build(&state, 16).expect("the menu builds");
        assert_ne!(menu.root(), 0);
        assert_ne!(menu.ansi_menu(), 0);
        assert_ne!(menu.ansi_menu(), menu.root());
        // Icons for the encoding rows and the root's own icon rows.
        assert!(
            menu.bitmap_count() >= 7,
            "the encoding icons are loaded: {}",
            menu.bitmap_count()
        );
        assert_eq!(
            menu.action_of(CMD_IMPORT_MAPPING),
            Some((Action::ImportMapping, String::from(IMPORT_MAPPING_LABEL)))
        );
        let ids = menu.ids();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "every row has its own command id");
        drop(menu);
    }

    #[cfg(windows)]
    #[test]
    fn only_the_encoding_submenu_answers_a_right_click() {
        let state = MenuState::default();
        let menu = ToolsMenu::build(&state, 16).expect("the menu builds");
        assert_eq!(
            menu.encoding_at(menu.ansi_menu(), 2)
                .map(|(index, label)| (index, label.to_owned())),
            Some((2, String::from("V3 (STM & Soumili)")))
        );
        // The root menu, the separator and the import row are not encoding rows.
        assert!(menu.encoding_at(menu.root(), 2).is_none());
        assert!(menu.encoding_at(menu.ansi_menu(), 7).is_none());
        assert!(menu.encoding_at(menu.ansi_menu(), 8).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn every_row_resolves_back_to_its_action() {
        let state = MenuState::default();
        let menu = ToolsMenu::build(&state, 16).expect("the menu builds");
        for id in menu.ids() {
            assert!(menu.action_of(id).is_some(), "id {id} resolves");
        }
        assert!(menu.action_of(0).is_none());
        assert!(menu.action_of(9999).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn encoding_rows_use_distinct_nonzero_ids_from_the_base() {
        let state = MenuState::default();
        let menu = ToolsMenu::build(&state, 16).expect("the menu builds");
        let labels = state.encoding_labels();
        for (index, label) in labels.iter().enumerate() {
            let id = CMD_ENCODING_BASE + u32::try_from(index).expect("row index fits");
            assert_ne!(id, 0);
            assert_eq!(
                menu.action_of(id),
                Some((Action::SelectEncoding(index), label.clone()))
            );
        }
        let ids = menu.ids();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "command ids must be distinct");
        assert!(ids.iter().all(|id| *id != 0), "no row may use id zero");
        assert_eq!(
            menu.action_of(CMD_IMPORT_MAPPING),
            Some((Action::ImportMapping, String::from(IMPORT_MAPPING_LABEL)))
        );
        assert_eq!(
            ids.iter().filter(|id| **id >= CMD_ENCODING_BASE).count(),
            labels.len() + 1
        );
    }

    #[cfg(windows)]
    #[test]
    fn no_window_shows_no_menu() {
        assert!(show_tools_menu(0, 0, 0, &MenuState::default()).is_none());
    }
}
