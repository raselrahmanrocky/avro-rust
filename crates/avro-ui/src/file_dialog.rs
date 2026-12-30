//! Native open/save file dialogs for layout import and export.

use std::path::{Path, PathBuf};

/// Asks the user for a layout file to import.
///
/// `initial_dir` is where the dialog opens, normally the layouts folder. Both
/// `.avrolayout` and `.json` filters are offered.
#[must_use]
pub fn open_layout(initial_dir: Option<&Path>) -> Option<PathBuf> {
    imp::dialog(false, initial_dir, "Import Keyboard Layout", "")
}

/// Asks the user where to save an exported layout.
///
/// The default name carries the `.avrolayout` extension; the user can pick the
/// `.json` filter instead to export the raw layout document.
#[must_use]
pub fn save_layout(initial_dir: Option<&Path>, suggested_name: &str) -> Option<PathBuf> {
    imp::dialog(true, initial_dir, "Export Keyboard Layout", suggested_name)
}

/// Asks the user for an ANSI mapping `.json` file to import.
///
/// `initial_dir` is where the dialog opens, normally the ANSI mappings folder.
#[must_use]
pub fn open_ansi_mapping(initial_dir: Option<&Path>) -> Option<PathBuf> {
    imp::ansi_dialog(false, initial_dir, "Import ANSI Mapping", "")
}

/// Asks the user where to save an exported ANSI mapping.
#[must_use]
pub fn save_ansi_mapping(initial_dir: Option<&Path>, suggested_name: &str) -> Option<PathBuf> {
    imp::ansi_dialog(true, initial_dir, "Export ANSI Mapping", suggested_name)
}

#[cfg(windows)]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
    const OFN_HIDEREADONLY: u32 = 0x0000_0004;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    /// `OFN_ENABLEHOOK`: lets the hook pin the common dialog topmost.
    const OFN_ENABLEHOOK: u32 = 0x0000_0100;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_EXPLORER: u32 = 0x0008_0000;
    /// `WM_INITDIALOG` / `WM_SHOWWINDOW`.
    const WM_INITDIALOG: u32 = 0x0110;
    const WM_SHOWWINDOW: u32 = 0x0018;

    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: isize,
        h_instance: isize,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_cust_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: isize,
        lp_template_name: *const u16,
        pv_reserved: *mut core::ffi::c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }

    #[link(name = "comdlg32")]
    unsafe extern "system" {
        fn GetOpenFileNameW(dialog: *mut OpenFileNameW) -> i32;
        fn GetSaveFileNameW(dialog: *mut OpenFileNameW) -> i32;
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn wide_str(text: &str) -> Vec<u16> {
        wide(OsStr::new(text))
    }

    /// Pins the common dialog to the topmost band as soon as it is shown.
    unsafe extern "system" fn dialog_hook(
        window: isize,
        message: u32,
        _wparam: usize,
        _lparam: isize,
    ) -> usize {
        if message == WM_INITDIALOG || message == WM_SHOWWINDOW {
            crate::dialog_utils::pin_dialog_topmost(window);
        }
        0
    }

    fn filter_pairs() -> Vec<u16> {
        let mut units: Vec<u16> = Vec::new();
        for part in [
            "Avro Layout (*.avrolayout)",
            "*.avrolayout",
            "JSON Layout (*.json)",
            "*.json",
            "All Files (*.*)",
            "*.*",
        ] {
            units.extend(part.encode_utf16());
            units.push(0);
        }
        units.push(0);
        units
    }

    fn ansi_filter_pairs() -> Vec<u16> {
        let mut units: Vec<u16> = Vec::new();
        for part in ["ANSI Mapping (*.json)", "*.json", "All Files (*.*)", "*.*"] {
            units.extend(part.encode_utf16());
            units.push(0);
        }
        units.push(0);
        units
    }

    pub(super) fn ansi_dialog(
        save: bool,
        initial_dir: Option<&Path>,
        title: &str,
        suggested_name: &str,
    ) -> Option<PathBuf> {
        dialog_with_filter(
            save,
            initial_dir,
            title,
            suggested_name,
            &ansi_filter_pairs(),
            "json",
        )
    }

    pub(super) fn dialog(
        save: bool,
        initial_dir: Option<&Path>,
        title: &str,
        suggested_name: &str,
    ) -> Option<PathBuf> {
        dialog_with_filter(
            save,
            initial_dir,
            title,
            suggested_name,
            &filter_pairs(),
            "avrolayout",
        )
    }

    fn dialog_with_filter(
        save: bool,
        initial_dir: Option<&Path>,
        title: &str,
        suggested_name: &str,
        filter: &[u16],
        default_extension: &str,
    ) -> Option<PathBuf> {
        let mut file_buffer = vec![0u16; 4096];
        let suggested: Vec<u16> = suggested_name.encode_utf16().collect();
        let copy = suggested.len().min(file_buffer.len() - 1);
        file_buffer[..copy].copy_from_slice(&suggested[..copy]);

        let title = wide_str(title);
        let default_extension = wide_str(default_extension);
        let initial_dir = initial_dir.and_then(|dir| {
            let text = dir.as_os_str();
            (!text.is_empty()).then(|| wide(text))
        });
        let flags = if save {
            OFN_EXPLORER
                | OFN_OVERWRITEPROMPT
                | OFN_PATHMUSTEXIST
                | OFN_NOCHANGEDIR
                | OFN_HIDEREADONLY
                | OFN_ENABLEHOOK
        } else {
            OFN_EXPLORER
                | OFN_FILEMUSTEXIST
                | OFN_PATHMUSTEXIST
                | OFN_NOCHANGEDIR
                | OFN_HIDEREADONLY
                | OFN_ENABLEHOOK
        };

        let mut dialog = OpenFileNameW {
            l_struct_size: u32::try_from(std::mem::size_of::<OpenFileNameW>()).unwrap_or(0),
            hwnd_owner: crate::dialog_utils::dialog_owner(),
            h_instance: 0,
            lpstr_filter: filter.as_ptr(),
            lpstr_custom_filter: std::ptr::null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: file_buffer.as_mut_ptr(),
            n_max_file: u32::try_from(file_buffer.len()).unwrap_or(0),
            lpstr_file_title: std::ptr::null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: initial_dir
                .as_ref()
                .map_or(std::ptr::null(), |dir| dir.as_ptr()),
            lpstr_title: title.as_ptr(),
            flags,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: default_extension.as_ptr(),
            l_cust_data: 0,
            lpfn_hook: dialog_hook as *const () as isize,
            lp_template_name: std::ptr::null(),
            pv_reserved: std::ptr::null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };

        // SAFETY: every pointer field in `dialog` points to a buffer that is
        // live for the duration of the call; the structure size is initialized.
        let accepted = unsafe {
            if save {
                GetSaveFileNameW(&raw mut dialog)
            } else {
                GetOpenFileNameW(&raw mut dialog)
            }
        };
        if accepted == 0 {
            return None;
        }
        let length = file_buffer
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(file_buffer.len());
        if length == 0 {
            return None;
        }
        Some(PathBuf::from(String::from_utf16_lossy(
            &file_buffer[..length],
        )))
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::{Path, PathBuf};

    pub(super) fn dialog(
        _save: bool,
        _initial_dir: Option<&Path>,
        _title: &str,
        _suggested_name: &str,
    ) -> Option<PathBuf> {
        None
    }

    pub(super) fn ansi_dialog(
        _save: bool,
        _initial_dir: Option<&Path>,
        _title: &str,
        _suggested_name: &str,
    ) -> Option<PathBuf> {
        None
    }
}
