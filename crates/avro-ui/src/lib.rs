//! Top Bar, Layout Viewer and Converter UI (plan §7) — Phase 3.
//!
//! The always on-top Top Bar and the Tauri Settings window are still
//! provisional (`docs/DECISIONS.md` R-D4). What is settled is the IME candidate
//! card: [`candidate_model`] holds its state machine and its two palettes, and
//! [`renderer`] paints it into premultiplied RGBA pixels with `tiny-skia` and
//! `cosmic-text`.
//!
//! Both are deliberately free of any platform API. A shell on any operating
//! system feeds the same [`candidate_model::CandidateViewModel`] into the same
//! [`renderer::CandidateRenderer`] and blits the answer, so the card cannot
//! look different on Windows than it does on Linux (`docs/DECISIONS.md` R-D38).
//!
//! What does exist besides is the data path the UI will read from: [`emoji`]
//! answers the three lookups an emoji picker makes, through `emojicon`
//! (`docs/DECISIONS.md` R-D17).
//!
//! [`topbar_state`] is the floating Top Bar's state and its hooks into an
//! `avro-core` session; it is plain Rust, so it needs no display and is covered
//! on every target. The window that draws it — modern vector artwork in Slint —
//! is behind the `topbar` feature, because the text service links this crate and
//! must not carry a windowing toolkit (R-D46).

/// The plan phase that implements this crate.
pub const PHASE: u8 = 3;

pub mod candidate_model;
/// Always-topmost, foreground and modal Win32 message boxes and dialogs.
pub mod dialog_utils;
/// Bounded engine-to-UI event bridge for the dedicated keyboard hook thread.
#[cfg(all(windows, feature = "topbar"))]
pub mod event_bridge;
/// Opening URLs, Windows settings pages and companion tools.
pub mod external;
/// Hotkey settings, display, capture and conflict rules.
pub mod hotkey;
/// The layout catalog the Top Bar menu shows, backed by the layouts folder.
pub mod layouts;
/// Working-set trimming for the idle keyboard host.
pub mod memory;
pub mod renderer;
pub mod topbar_state;
/// Shared Win32 extended styles for floating tool windows and dialogs.
#[cfg(all(windows, feature = "settings-file"))]
pub mod window_style;

/// The floating Top Bar window and its controller (R-D46).
///
/// It is behind the `topbar` feature: a shell blits the candidate card and must
/// not link a windowing toolkit to do it. [`topbar_state`] - the part that
/// decides what the bar shows - is always available and needs no display.
#[cfg(feature = "topbar")]
pub mod topbar;

/// The Top Bar menu's check, radio, arrow and hover visuals, rendered by the
/// Windows menu theme engine instead of image files.
#[cfg(feature = "topbar")]
mod menu_theme;

/// Where the Top Bar was the last time the user dragged it (R-D46).
///
/// It is behind the same feature as the window, because it is the window's own
/// position in the shell's `settings.json`.
#[cfg(feature = "topbar")]
pub mod topbar_position;

/// The Top Bar's emblem cursor: the original's `crMultiDrag` pointer.
///
/// It is behind `topbar` because it is installed on the bar window itself.
#[cfg(feature = "topbar")]
pub mod topbar_cursor;

/// The Top Bar's hover hint, in a popup window of its own, the way the
/// original's `THintWindow` is (`docs/DECISIONS.md` R-D46).
///
/// It is behind `topbar` because it is the bar window's own behaviour.
#[cfg(feature = "topbar")]
pub mod topbar_hint;

/// The Top Bar's global hotkeys and the Options dialog's hotkey capture,
/// through a low-level Windows keyboard hook.
///
/// It is available with `topbar` and with `settings` so the Options dialog can
/// capture hotkeys even when the bar is not running; off Windows it is a stub
/// and the matching rules stay testable.
#[cfg(any(feature = "topbar", feature = "settings"))]
pub mod topbar_hotkeys;

/// The Top Bar's fade while it is inactive (`docs/DECISIONS.md` R-D53).
///
/// It is behind `topbar` because it is the window's own behaviour, and it holds
/// no session state: the percentage is the Settings dialog's, and this turns it
/// into the alpha a layered window takes.
#[cfg(feature = "topbar")]
pub mod topbar_transparency;

/// Native open/save dialogs for importing and exporting layouts.
#[cfg(feature = "topbar")]
pub mod file_dialog;

/// The built-in keyboard layout preview window.
///
/// It is opened on demand from the Top Bar or `--layout-viewer`, draws with
/// Win32 GDI on Windows, and holds no resources in the background host while
/// closed.
#[cfg(feature = "topbar")]
pub mod layout_viewer;

/// The self-contained TSF registration helper behind `--install-tsf` and
/// `--uninstall-tsf`.
///
/// It copies the DLLs that sit beside `Avro Keyboard.exe`, registers them with
/// `regsvr32`, updates the `bn-BD` language profile and elevates itself through
/// UAC when needed.
#[cfg(all(feature = "topbar", feature = "settings"))]
pub mod tsf_setup;

/// The "Customize Avro Keyboard" dialog's options, in the shell's settings file
/// (`docs/DECISIONS.md` R-D48, R-D49).
///
/// It is behind `settings-file` rather than `settings` because it holds no
/// Slint type: a headless tool that only wants to read the options the dialog
/// saved does not link a windowing toolkit to do it.
#[cfg(feature = "settings-file")]
pub mod settings_file;

/// The table that turns a Top Bar menu entry into a change to those options
/// (`docs/DECISIONS.md` R-D50).
///
/// It needs the options to exist, which is `settings-file`, and nothing else
/// except the bar it pushes them into, which is behind `topbar`.
#[cfg(feature = "settings-file")]
pub mod shell_options;

/// Windows input-language switching and observation between the Top Bar and
/// the operating system's active keyboard profile.
#[cfg(feature = "settings-file")]
pub mod locale_sync;

/// Dynamic access to `input.dll!InstallLayoutOrTip` for language-bar tips.
#[cfg(feature = "settings-file")]
pub mod input_dll;

/// Keyman-style dynamic registration and teardown of Avro's TSF profiles.
#[cfg(feature = "settings-file")]
pub mod tsf_lifecycle;

/// Applies the Settings dialog's options to Windows where the option lives
/// outside a window: the autostart entry and the input-language switch.
#[cfg(feature = "settings-file")]
pub mod system_settings;

/// The system tray icon that the "Minimize to tray" and startup-mode options
/// need.
#[cfg(feature = "topbar")]
pub mod tray;

/// Menu icons as 32-bit premultiplied-alpha `HBITMAP` values, from SVG, ICO and
/// PNG sources.
///
/// It is behind `native-menu`: a text service must not carry an SVG rasteriser,
/// and the Slint-drawn menus need no `hbmpItem`.
#[cfg(all(windows, feature = "native-menu"))]
pub mod icon_loader;

/// The native Win32 popup menus: the Tools hierarchy, the encoding submenu, and
/// the right-click context menu that `WM_MENURBUTTONUP` opens with `TPM_RECURSE`.
#[cfg(all(windows, feature = "native-menu"))]
pub mod native_menu;

/// The window procedure that owns a native menu, and the demo that shows it.
#[cfg(all(windows, feature = "native-menu"))]
pub mod wnd_proc;

/// The Top Bar's gear button menu, shown as a native Win32 popup and reported
/// through the bar's existing `menu-command` and `context-command` callbacks.
///
/// It is behind `native-menu`, which `topbar` enables, so the bar always has it
/// and a build without the bar carries no menu code.
#[cfg(all(windows, feature = "native-menu", feature = "topbar"))]
pub mod tools_menu;

/// Fade-in of a window when it opens. The Settings dialog uses the Top Bar's
/// 50-alpha / 50 ms step ladder.
#[cfg(any(feature = "topbar", feature = "settings"))]
pub mod window_fade;

/// The standard centered, foreground presentation every Avro window uses.
#[cfg(any(feature = "topbar", feature = "settings"))]
pub mod window_presentation;

/// The startup splash window ("Show splash screen at startup").
#[cfg(feature = "topbar")]
pub mod splash;

/// The layered candidate popup the low-level hook backend shows when the host
/// window has no TSF text service.
#[cfg(all(windows, feature = "topbar"))]
pub mod hook_candidates;

/// Backend routing lifecycle: the single owner of the low-level hook thread
/// and the TSF profile reconciliation that follows the engine preference.
///
/// It is behind `windows` and `topbar` because only the Top Bar host decides
/// which input backends run.
#[cfg(all(windows, feature = "topbar"))]
pub mod input_engine;

/// Per-window keyboard mode memory when "Keyboard Mode Switching" is per
/// application window.
pub mod window_mode;

/// A running Top Bar with the Options dialog attached (`docs/DECISIONS.md`
/// R-D50).
///
/// It is the one place that joins the two windows, and it needs both of them:
/// the dialog is `settings` and the bar is `topbar`.
#[cfg(all(feature = "settings", feature = "topbar"))]
pub mod shell;

/// The "Customize Avro Keyboard" dialog: its seven pages, drawn in Slint.
///
/// It is behind the `settings` feature for the same reason the bar is behind
/// `topbar`: a shell that only blits the candidate card must not link a
/// windowing toolkit, and the text service links this crate.
#[cfg(feature = "settings")]
pub mod settings;

/// Emoji lookup for the picker: emoticon, GitHub shortcode and Bengali name.
///
/// The tables come from `emojicon` (MIT) and are compiled into the binary, so
/// there is no file to load or ship beside it. Both are built once per process
/// and shared; a picker can call these on every keystroke.
pub mod emoji {
    use std::sync::OnceLock;

    use emojicon::{BengaliEmoji, Emojicon};

    /// The emoticon/shortcode table.
    fn emoticons() -> &'static Emojicon {
        static TABLE: OnceLock<Emojicon> = OnceLock::new();
        TABLE.get_or_init(Emojicon::new)
    }

    /// The Bengali-name table.
    fn bengali() -> &'static BengaliEmoji {
        static TABLE: OnceLock<BengaliEmoji> = OnceLock::new();
        TABLE.get_or_init(BengaliEmoji::new)
    }

    /// The emoji an emoticon stands for, if the emoticon is known.
    ///
    /// ```
    /// assert_eq!(avro_ui::emoji::by_emoticon("B-)"), Some("😎"));
    /// ```
    #[must_use]
    pub fn by_emoticon(emoticon: &str) -> Option<&'static str> {
        emoticons().get_by_emoticon(emoticon)
    }

    /// Every emoji a GitHub shortcode names, in the table's order.
    ///
    /// ```
    /// assert_eq!(avro_ui::emoji::by_name("cool"), ["😎", "🆒"]);
    /// ```
    #[must_use]
    pub fn by_name(name: &str) -> Vec<&'static str> {
        emoticons()
            .get_by_name(name)
            .map(Iterator::collect)
            .unwrap_or_default()
    }

    /// Every emoji a Bengali name names, in the table's order.
    ///
    /// ```
    /// assert_eq!(avro_ui::emoji::by_bengali_name("কুল"), ["🆒", "😎"]);
    /// ```
    #[must_use]
    pub fn by_bengali_name(name: &str) -> Vec<&'static str> {
        bengali()
            .get(name)
            .map(Iterator::collect)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ui_names_its_phase() {
        assert_eq!(PHASE, 3);
    }

    #[test]
    fn an_emoticon_finds_its_emoji() {
        assert_eq!(emoji::by_emoticon("B-)"), Some("😎"));
        // docs.rs still shows 😊 for this one; emojicon 0.5 answers 😃, and the
        // table is what the user sees.
        assert_eq!(emoji::by_emoticon(":-]"), Some("😃"));
    }

    #[test]
    fn an_unknown_emoticon_finds_nothing() {
        assert_eq!(emoji::by_emoticon("not-an-emoticon"), None);
    }

    #[test]
    fn a_github_shortcode_finds_every_emoji_it_names() {
        assert_eq!(emoji::by_name("cool"), ["😎", "🆒"]);
        assert_eq!(emoji::by_name("smile"), ["😀", "😄"]);
    }

    #[test]
    fn an_unknown_shortcode_finds_nothing() {
        assert!(emoji::by_name("no-such-shortcode").is_empty());
    }

    #[test]
    fn a_bengali_name_finds_every_emoji_it_names() {
        assert_eq!(emoji::by_bengali_name("কুল"), ["🆒", "😎"]);
        assert_eq!(emoji::by_bengali_name("লল"), ["😂", "🤣"]);
    }

    #[test]
    fn an_unknown_bengali_name_finds_nothing() {
        assert!(emoji::by_bengali_name("অজানা-নাম").is_empty());
    }
}
