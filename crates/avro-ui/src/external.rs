//! Opening URLs, Windows settings pages and companion tools.
//!
//! The standalone demo has no updater, resource browser or companion tools of
//! its own, so menu entries that name them hand the target to the desktop with
//! `ShellExecuteW`: a web address opens in the default browser, a `ms-settings:`
//! URI opens the matching Windows Settings page, and a tool that is actually
//! present beside the executable is started. When a companion tool is absent the
//! user gets a short message box instead of a silent console line.

/// The menu name of the text converter companion tool.
pub const TOOL_TEXT_CONVERTER: &str = "Text Converter";
/// The menu name of the spell checker companion tool.
pub const TOOL_SPELL_CHECKER: &str = "Spell Checker";
/// The menu name of the fixed layout editor companion tool.
pub const TOOL_LAYOUT_EDITOR: &str = "Layout Editor";
/// The menu name of the layout viewer companion tool.
pub const TOOL_LAYOUT_VIEWER: &str = "Layout Viewer";
/// The menu name of the Avro Mouse companion tool.
pub const TOOL_AVRO_MOUSE: &str = "Avro Mouse";
/// The menu name of the skin designer companion tool.
pub const TOOL_SKIN_DESIGNER: &str = "Skin Designer";

/// Opens a URL or Windows shell target (`https://…`, `ms-settings:…`, or a path).
/// Returns whether the shell accepted it.
pub fn open_target(target: &str) -> bool {
    imp::open_target(target)
}

/// Opens a local folder with the desktop shell. Returns whether it was accepted.
pub fn open_path(path: &std::path::Path) -> bool {
    imp::open_path(path)
}

/// Starts a companion Avro tool if it is present, or explains that it is not.
///
/// The Layout Viewer is built into this executable and is spawned as the
/// `--layout-viewer` sub-command instead of looking for a helper executable.
pub fn launch_tool(name: &str) {
    #[cfg(feature = "topbar")]
    if name == TOOL_LAYOUT_VIEWER {
        if !crate::layout_viewer::spawn_active() {
            notice(
                "Avro Keyboard",
                "Layout Viewer could not be opened in this build.",
            );
        }
        return;
    }
    imp::launch_tool(name);
}

/// Shows a short information message in a native box.
pub fn notice(title: &str, text: &str) {
    imp::notice(title, text);
}

/// Asks a Yes/No question in a native warning box; `true` means Yes.
pub fn confirm(title: &str, text: &str) -> bool {
    imp::confirm(title, text)
}

#[cfg(windows)]
mod imp {
    use std::ffi::{OsStr, OsString};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use super::{
        TOOL_AVRO_MOUSE, TOOL_LAYOUT_EDITOR, TOOL_LAYOUT_VIEWER, TOOL_SKIN_DESIGNER,
        TOOL_SPELL_CHECKER, TOOL_TEXT_CONVERTER,
    };

    /// `SW_SHOWNORMAL`.
    const SW_SHOWNORMAL: i32 = 1;
    /// `MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST`.
    const MB_INFO: u32 = 0x0000_0040 | 0x0001_0000 | 0x0004_0000;
    /// `MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST`.
    const MB_ASK: u32 = 0x0000_0004 | 0x0000_0030 | 0x0000_0100 | 0x0001_0000 | 0x0004_0000;
    /// The `IDYES` message-box result.
    const IDYES: i32 = 6;

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: isize,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show_command: i32,
        ) -> isize;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(window: isize, text: *const u16, caption: *const u16, kind: u32) -> i32;
        fn GetActiveWindow() -> isize;
        fn GetForegroundWindow() -> isize;
    }

    /// The window a message box belongs to, so it centers on the app that
    /// raised it and cannot appear behind another process.
    fn message_owner() -> isize {
        // SAFETY: both probes take no arguments and return plain handles.
        unsafe {
            let active = GetActiveWindow();
            if active != 0 {
                active
            } else {
                GetForegroundWindow()
            }
        }
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Runs `ShellExecuteW("open", target)` with a native wide string, so paths
    /// outside ASCII are passed unchanged.
    fn shell_open(target: &OsStr) -> bool {
        let operation = wide(OsStr::new("open"));
        let file = wide(target);
        // SAFETY: both strings are live and NUL-terminated for the duration of
        // the call; no other pointer argument is passed.
        let result = unsafe {
            ShellExecuteW(
                0,
                operation.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        result > 32
    }

    pub(super) fn open_target(target: &str) -> bool {
        shell_open(OsStr::new(target))
    }

    pub(super) fn open_path(path: &Path) -> bool {
        shell_open(path.as_os_str())
    }

    /// The executable a companion tool name maps to, relative to this binary.
    fn tool_command(name: &str) -> Option<(OsString, &'static str)> {
        match name {
            TOOL_TEXT_CONVERTER => Some((
                Path::new("converter")
                    .join("AvroTextConverter.exe")
                    .into_os_string(),
                "Avro Text Converter",
            )),
            TOOL_SPELL_CHECKER => Some((
                OsString::from("Avro Spell Checker.exe"),
                "Avro Spell Checker",
            )),
            TOOL_LAYOUT_EDITOR => Some((
                OsString::from("Layout Editor.exe"),
                "Keyboard Layout Editor",
            )),
            TOOL_LAYOUT_VIEWER => Some((OsString::from("Layout Viewer.exe"), "Layout Viewer")),
            TOOL_AVRO_MOUSE => Some((OsString::from("Avro Mouse.exe"), "Avro Mouse")),
            TOOL_SKIN_DESIGNER => Some((OsString::from("Skin Designer.exe"), "Skin Designer")),
            _ => None,
        }
    }

    pub(super) fn launch_tool(name: &str) {
        if let Some((relative, caption)) = tool_command(name) {
            let path = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|folder| folder.join(&relative)));
            if let Some(path) = path
                && path.is_file()
                && shell_open(path.as_os_str())
            {
                return;
            }
            notice(
                "Avro Keyboard",
                &format!("{caption} is not included in this build."),
            );
            return;
        }
        notice(
            "Avro Keyboard",
            &format!("{name} is not available in this build."),
        );
    }

    pub(super) fn notice(title: &str, text: &str) {
        let text = wide(OsStr::new(text));
        let caption = wide(OsStr::new(title));
        // SAFETY: both strings are live and NUL-terminated for the call.
        unsafe {
            MessageBoxW(message_owner(), text.as_ptr(), caption.as_ptr(), MB_INFO);
        }
    }

    pub(super) fn confirm(title: &str, text: &str) -> bool {
        let text = wide(OsStr::new(text));
        let caption = wide(OsStr::new(title));
        // SAFETY: both strings are live and NUL-terminated for the call.
        let result =
            unsafe { MessageBoxW(message_owner(), text.as_ptr(), caption.as_ptr(), MB_ASK) };
        result == IDYES
    }
}

#[cfg(not(windows))]
mod imp {
    pub(super) fn open_target(target: &str) -> bool {
        eprintln!("Open => {target}");
        false
    }

    pub(super) fn open_path(path: &std::path::Path) -> bool {
        eprintln!("Open => {}", path.display());
        false
    }

    pub(super) fn launch_tool(name: &str) {
        eprintln!("Launch => {name}");
    }

    pub(super) fn notice(title: &str, text: &str) {
        eprintln!("{title}: {text}");
    }

    pub(super) fn confirm(title: &str, text: &str) -> bool {
        eprintln!("{title}: {text} -> No");
        false
    }
}
