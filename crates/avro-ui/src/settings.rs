//! The "Customize Avro Keyboard" dialog (`ui/settings_fluent_light.slint`) and
//! the 37 options it edits.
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

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use avro_config::EnabledProfilesConfig;
use slint::{ComponentHandle as _, Global as _, Model as _, SharedString};

use crate::hotkey;
use crate::settings_file::{self, AvroSettingsState};
use crate::shell_options;

/// The feature names the hotkey fields are numbered by, exactly as the
/// original registers them for its conflict prompt.
const HOTKEY_NAMES: [(i32, &str); 5] = [
    (1, "Keyboard Mode Switch"),
    (2, "Output Mode Toggle"),
    (3, "Spell Checker Launcher"),
    (4, "Text Converter Launcher"),
    (5, "Layout Switch"),
];

/// Which field is capturing and the value it had when it gained focus.
#[derive(Default)]
struct CaptureContext {
    which: i32,
    old: String,
}

/// Copies `options` into the window, so every control shows them.
pub fn apply(ui: &SettingsWindow, options: &AvroSettingsState) {
    let settings = Settings::get(ui);
    settings.set_start_with_windows(options.start_with_windows);
    settings.set_show_splash_at_startup(options.show_splash_at_startup);
    settings.set_startup_run_mode(options.startup_run_mode);
    settings.set_auto_check_updates(options.auto_check_updates);
    settings.set_include_beta_updates(options.include_beta_updates);
    settings.set_close_button_mode(options.close_button_mode);
    settings.set_input_backend_mode(options.input_backend_mode);
    settings.set_semi_transparent(options.semi_transparent);
    settings.set_transparency_level(options.transparency_level.round().clamp(0.0, 255.0) as i32);
    AppTheme::get(ui).set_theme_mode(options.selected_theme_idx);
    settings.set_hotkey_mode_switch(SharedString::from(hotkey::display_setting(
        &options.hotkey_mode_switch,
    )));
    settings.set_hotkey_output_toggle(SharedString::from(hotkey::display_setting(
        &options.hotkey_output_toggle,
    )));
    settings.set_hotkey_spell_checker(SharedString::from(hotkey::display_setting(
        &options.hotkey_spell_checker,
    )));
    settings.set_hotkey_text_converter(SharedString::from(hotkey::display_setting(
        &options.hotkey_text_converter,
    )));
    settings.set_hotkey_layout_switcher(SharedString::from(hotkey::display_setting(
        &options.hotkey_layout_switcher,
    )));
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
    // The ANSI encoding list: the seven shipped rows plus any imported custom
    // mappings in the profile's mappings folder, in menu order.
    let label_strings: Vec<String> = avro_config::ansi_mappings::ansi_mapping_labels(
        avro_config::ansi_mappings::default_ansi_mappings_dir().as_deref(),
    );
    let index = label_strings
        .iter()
        .position(|label| label == &options.ansi_encoding)
        .unwrap_or(avro_config::ansi_mappings::DEFAULT_ANSI_ENCODING_INDEX);
    let labels: Vec<SharedString> = label_strings.into_iter().map(SharedString::from).collect();
    settings.set_ansi_encodings(slint::ModelRc::new(std::rc::Rc::new(
        slint::VecModel::from(labels),
    )));
    settings.set_ansi_encoding_index(i32::try_from(index).unwrap_or(1));
    settings.set_mode_switch_scope_idx(options.mode_switch_scope_idx);
    settings.set_enable_profile_phonetic(options.enabled_profiles.phonetic);
    settings.set_enable_profile_fixed(options.enabled_profiles.fixed);
    settings.set_enable_profile_ansi(options.enabled_profiles.ansi);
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
        input_backend_mode: clamp_choice(settings.get_input_backend_mode(), 3),
        semi_transparent: settings.get_semi_transparent(),
        transparency_level: settings.get_transparency_level().clamp(0, 255) as f32,
        selected_theme_idx: clamp_choice(AppTheme::get(ui).get_theme_mode(), 4),
        hotkey_mode_switch: hotkey_setting(&settings.get_hotkey_mode_switch()),
        hotkey_output_toggle: hotkey_setting(&settings.get_hotkey_output_toggle()),
        hotkey_spell_checker: hotkey_setting(&settings.get_hotkey_spell_checker()),
        hotkey_text_converter: hotkey_setting(&settings.get_hotkey_text_converter()),
        hotkey_layout_switcher: hotkey_setting(&settings.get_hotkey_layout_switcher()),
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
        ansi_encoding: ansi_encoding_label(ui),
        mode_switch_scope_idx: clamp_choice(settings.get_mode_switch_scope_idx(), 2),
        enabled_profiles: EnabledProfilesConfig {
            phonetic: settings.get_enable_profile_phonetic(),
            fixed: settings.get_enable_profile_fixed(),
            ansi: settings.get_enable_profile_ansi(),
        },
        show_hotkeys_on_menu: settings.get_show_hotkeys_on_menu(),
        show_ansi_warning: settings.get_show_ansi_warning(),
        enable_ctrl_alt_v_unicode: settings.get_enable_ctrl_alt_v_unicode(),
        enable_ctrl_alt_b_ansi: settings.get_enable_ctrl_alt_b_ansi(),
        ignore_caps_lock: settings.get_ignore_caps_lock(),
    }
}

/// The label of the encoding row the dialog currently shows.
///
/// The combo's `current-index` points into the encoding list the dialog was
/// given; the label is that row's string, or the default when the index is out
/// of range.
fn ansi_encoding_label(ui: &SettingsWindow) -> String {
    let settings = Settings::get(ui);
    let index = settings.get_ansi_encoding_index().max(0) as usize;
    let model = settings.get_ansi_encodings();
    if index < model.row_count()
        && let Some(label) = model.row_data(index)
    {
        label.to_string()
    } else {
        avro_config::ansi_mappings::DEFAULT_ANSI_ENCODING.to_owned()
    }
}

fn clamp_choice(value: i32, count: i32) -> i32 {
    value.clamp(0, count - 1)
}

/// The field text ("Ctrl + Alt + T" or "None") as a stored setting.
fn hotkey_setting(display: &str) -> String {
    hotkey::normalize_setting(display).unwrap_or_default()
}

/// The display text of one hotkey field by feature number (1 through 5).
fn hotkey_field(ui: &SettingsWindow, index: i32) -> String {
    let settings = Settings::get(ui);
    match index {
        1 => settings.get_hotkey_mode_switch().to_string(),
        2 => settings.get_hotkey_output_toggle().to_string(),
        3 => settings.get_hotkey_spell_checker().to_string(),
        4 => settings.get_hotkey_text_converter().to_string(),
        5 => settings.get_hotkey_layout_switcher().to_string(),
        _ => String::new(),
    }
}

/// Writes one hotkey field's display text by feature number.
fn set_hotkey_field(ui: &SettingsWindow, index: i32, value: &str) {
    let settings = Settings::get(ui);
    let value = SharedString::from(value);
    match index {
        1 => settings.set_hotkey_mode_switch(value),
        2 => settings.set_hotkey_output_toggle(value),
        3 => settings.set_hotkey_spell_checker(value),
        4 => settings.set_hotkey_text_converter(value),
        5 => settings.set_hotkey_layout_switcher(value),
        _ => {}
    }
}

/// Ends hotkey capture in the dialog and releases the system hook.
fn end_capture(ui: &SettingsWindow) {
    ui.set_hotkey_preview_active(false);
    ui.set_hotkey_preview(SharedString::from(""));
    if ui.get_capturing_hotkey() != 0 {
        ui.set_capturing_hotkey(0);
    }
    crate::topbar_hotkeys::end_capture();
}

/// Paints the live pressed-modifier preview (`"Ctrl + Alt + "`) on the focused
/// field; an empty text restores the committed value.
fn show_capture_preview(ui: &SettingsWindow, text: &str) {
    if text.is_empty() {
        ui.set_hotkey_preview_active(false);
        ui.set_hotkey_preview(SharedString::from(""));
        return;
    }
    // A held modifier repeats the same preview; repainting it would restart
    // the caret and flicker, so the original skips identical text.
    if ui.get_hotkey_preview_active() && ui.get_hotkey_preview().as_str() == text {
        return;
    }
    ui.set_hotkey_preview(SharedString::from(text));
    ui.set_hotkey_preview_active(true);
}

/// Applies one hook commit to the dialog, following `CommitCapture` in the
/// original:
///
/// * empty text is Esc: restore the value the field had on focus;
/// * `None` clears the field;
/// * a combination conflicting with another field asks the conflict prompt;
///   Yes clears the other field, No/Cancel restores the value this field had
///   before the commit.
pub(crate) fn apply_capture_commit<F>(
    ui: &SettingsWindow,
    which: i32,
    text: &str,
    focus_value: &str,
    ask_conflict: F,
) where
    F: Fn(&str, &str) -> bool,
{
    let trimmed = text.trim();
    if trimmed.is_empty() {
        set_hotkey_field(ui, which, focus_value);
    } else if trimmed.eq_ignore_ascii_case("None") {
        set_hotkey_field(ui, which, "");
    } else {
        let previous = hotkey_field(ui, which);
        let mut conflict = None;
        for (index, name) in HOTKEY_NAMES {
            if index != which && hotkey::settings_equal(&hotkey_field(ui, index), trimmed) {
                conflict = Some((index, name));
                break;
            }
        }
        if let Some((index, name)) = conflict {
            if !ask_conflict(trimmed, name) {
                set_hotkey_field(ui, which, &previous);
                end_capture(ui);
                return;
            }
            set_hotkey_field(ui, index, "");
        }
        let display = hotkey::capture_setting_display(trimmed);
        set_hotkey_field(ui, which, &display);
    }
    end_capture(ui);
}

/// The original's `ResolveHotkeyConflict`: a native warning box with the same
/// title, message, buttons and default button (Cancel), returning Yes only.
#[cfg(windows)]
fn ask_conflict(new_hotkey: &str, feature_name: &str) -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(window: isize, text: *const u16, caption: *const u16, kind: u32) -> i32;
        fn GetActiveWindow() -> isize;
    }

    let message = format!(
        "The hotkey \"{new_hotkey}\" conflicts with the hotkey selected for \"{feature_name}\". If you continue, the hotkey for \"{feature_name}\" will be cleared. Continue?"
    );
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
    let text = wide(&message);
    let caption = wide("Hotkey Conflict");
    const MB_YESNOCANCEL: u32 = 0x0000_0003;
    const MB_ICONWARNING: u32 = 0x0000_0030;
    const MB_DEFBUTTON3: u32 = 0x0000_0200;
    const MB_SETFOREGROUND: u32 = 0x0001_0000;
    const MB_TOPMOST: u32 = 0x0004_0000;
    const IDYES: i32 = 6;
    crate::topbar_hotkeys::set_capture_paused(true);
    // SAFETY: both strings are NUL-terminated and live for the whole call.
    let result = unsafe {
        MessageBoxW(
            GetActiveWindow(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_YESNOCANCEL | MB_ICONWARNING | MB_DEFBUTTON3 | MB_SETFOREGROUND | MB_TOPMOST,
        )
    };
    crate::topbar_hotkeys::set_capture_paused(false);
    result == IDYES
}

/// Other platforms have no native conflict box; treat it as Cancel.
#[cfg(not(windows))]
fn ask_conflict(_new_hotkey: &str, _feature_name: &str) -> bool {
    false
}

/// Gives the dialog's Help, Install Locale and Auto-correct buttons their
/// default actions. A shell that wants different behaviour binds its own
/// callbacks afterwards.
pub fn bind_dialog_links(ui: &SettingsWindow) {
    ui.on_open_help(|| {
        let _ = crate::external::open_target(shell_options::URL_TELEGRAM);
    });

    let enabled = ui.as_weak();
    ui.on_install_locale(move || {
        let _ = crate::external::open_target("ms-settings:regionlanguage");
        if let Some(ui) = enabled.upgrade() {
            ui.set_status_text(SharedString::from("Opening Windows language settings..."));
        }
    });

    let enabled = ui.as_weak();
    ui.on_edit_autocorrect(move || {
        if let Some(ui) = enabled.upgrade() {
            ui.set_status_text(SharedString::from(
                "Auto-correct entries editor is not included in this build.",
            ));
        }
    });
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
pub fn bind_settings_file(ui: &SettingsWindow, path: PathBuf) {
    bind_settings(ui, Some(path), |_| {});
}

/// The same binding, with an optional settings file and `on_applied` told what
/// the user just applied. Without a file, Apply still updates the window and
/// the running bar, and the dialog's buttons and hotkey capture still work.
pub fn bind_settings<F>(ui: &SettingsWindow, path: Option<PathBuf>, on_applied: F)
where
    F: Fn(AvroSettingsState) + 'static,
{
    bind_settings_with_close(ui, path, on_applied, || {});
}

/// Like [`bind_settings`], and calls `on_closed` after Ok, Cancel or the native
/// close button has hidden the dialog. The owner uses it to drop the window so
/// a closed dialog leaves no resources behind.
pub fn bind_settings_with_close<F, C>(
    ui: &SettingsWindow,
    path: Option<PathBuf>,
    on_applied: F,
    on_closed: C,
) where
    F: Fn(AvroSettingsState) + 'static,
    C: Fn() + 'static,
{
    bind_titlebar_theme(ui);
    bind_dialog_links(ui);

    // The capture session lives in the low-level hook. Installing it here
    // makes capture work for the standalone dialog too, without replacing a
    // running Top Bar's action handler.
    if !crate::topbar_hotkeys::is_installed() {
        let _ = crate::topbar_hotkeys::install(|_| {});
    }

    let on_closed: Rc<dyn Fn()> = Rc::new(on_closed);

    let enabled = ui.as_weak();
    ui.global::<Settings>().on_capture_stop_requested(move || {
        if let Some(ui) = enabled.upgrade() {
            end_capture(&ui);
        }
    });

    let capture_context = Rc::new(RefCell::new(CaptureContext::default()));
    {
        let enabled = ui.as_weak();
        let context = Rc::clone(&capture_context);
        ui.on_hotkey_capture_started(move |which| {
            let Some(ui) = enabled.upgrade() else {
                return;
            };
            let old = hotkey_field(&ui, which);
            {
                let mut capture = context.borrow_mut();
                capture.which = which;
                capture.old = old;
            }
            ui.set_hotkey_preview_active(false);
            ui.set_hotkey_preview(SharedString::from(""));

            let weak_preview = ui.as_weak();
            let preview_context = Rc::clone(&context);
            let weak_commit = ui.as_weak();
            let commit_context = Rc::clone(&context);
            crate::topbar_hotkeys::begin_capture(
                move |text| {
                    let Some(ui) = weak_preview.upgrade() else {
                        return;
                    };
                    let which = preview_context.borrow().which;
                    if ui.get_capturing_hotkey() != which {
                        return;
                    }
                    show_capture_preview(&ui, &text);
                },
                move |text| {
                    let Some(ui) = weak_commit.upgrade() else {
                        return;
                    };
                    let (which, old) = {
                        let capture = commit_context.borrow();
                        (capture.which, capture.old.clone())
                    };
                    if ui.get_capturing_hotkey() != which {
                        return;
                    }
                    apply_capture_commit(&ui, which, &text, &old, ask_conflict);
                },
            );
        });
    }

    let enabled = ui.as_weak();
    ui.on_hotkey_capture_ended(move |_which| {
        if let Some(ui) = enabled.upgrade() {
            end_capture(&ui);
        }
    });

    let enabled = ui.as_weak();
    let apply_path = path.clone();
    ui.on_apply_settings(move || {
        if let Some(ui) = enabled.upgrade() {
            end_capture(&ui);
            let options = collect(&ui);
            if let Some(path) = &apply_path {
                match settings_file::save(path, &options) {
                    Ok(()) => ui.set_status_text(SharedString::from("Settings saved.")),
                    Err(error) => {
                        eprintln!("Settings were not saved to {}: {error}", path.display());
                        ui.set_status_text(SharedString::from("Could not save settings."));
                    }
                }
            } else {
                ui.set_status_text(SharedString::from("Settings applied."));
            }
            on_applied(options);
        }
    });

    let enabled = ui.as_weak();
    let cancel_path = path.clone();
    let cancel_closed = Rc::clone(&on_closed);
    ui.on_cancel_clicked(move || {
        if let Some(ui) = enabled.upgrade() {
            dismiss(&ui, cancel_path.as_deref());
            cancel_closed();
        }
    });

    let enabled = ui.as_weak();
    let ok_closed = Rc::clone(&on_closed);
    ui.on_ok_clicked(move || {
        if let Some(ui) = enabled.upgrade() {
            end_capture(&ui);
            let _ = ui.hide();
            ok_closed();
        }
    });

    let enabled = ui.as_weak();
    let close_path = path.clone();
    let close_closed = Rc::clone(&on_closed);
    ui.on_close_requested(move || {
        if let Some(ui) = enabled.upgrade() {
            dismiss(&ui, close_path.as_deref());
            close_closed();
        }
    });

    let enabled = ui.as_weak();
    let native_path = path;
    ui.window().on_close_requested(move || {
        if let Some(ui) = enabled.upgrade() {
            dismiss(&ui, native_path.as_deref());
            on_closed();
        }
        slint::CloseRequestResponse::HideWindow
    });
}

/// Shows the dialog, fading it in when it was hidden.
///
/// The fade uses the Top Bar's 50-alpha / 50 ms steps. Showing a dialog that
/// is already visible only brings it to the front.
///
/// # Errors
///
/// [`slint::PlatformError`] when the window cannot be shown.
pub fn show(ui: &SettingsWindow) -> Result<(), slint::PlatformError> {
    let visible = ui.window().is_visible();
    let options = crate::window_presentation::dialog_options();
    let result = if visible {
        ui.show()
    } else {
        crate::window_fade::show_fading_in(DIALOG_TITLE, || ui.show())
    };
    if result.is_ok() {
        if !visible {
            // The native window appears only when the event loop runs; asking
            // for the centered position first keeps the dialog from flashing at
            // the backend's default spot before the pipeline places it exactly.
            crate::window_presentation::place_slint_window(ui.window(), options);
        }
        crate::window_presentation::present_avro_window_when_ready(DIALOG_TITLE, options);
    }
    result
}

/// Opens the dialog, with the options the user saved last time.
///
/// # Errors
///
/// Fails when no windowing backend is compiled in or the window cannot be made.
pub fn run() -> Result<(), slint::PlatformError> {
    let ui = SettingsWindow::new()?;
    let path = settings_file::settings_path();
    if let Some(path) = &path {
        load(&ui, path);
    }
    bind_settings(&ui, path, |_| {});
    show(&ui)?;
    slint::run_event_loop_until_quit()
}

/// Closes the dialog as Cancel: restores the saved options, releases hotkey
/// capture and clears the status line.
fn dismiss(ui: &SettingsWindow, path: Option<&Path>) {
    if let Some(path) = path {
        load(ui, path);
    }
    end_capture(ui);
    ui.set_status_text(SharedString::from(""));
    let _ = ui.hide();
}

/// Keeps the native Windows title bar in step with the dialog's theme.
fn bind_titlebar_theme(ui: &SettingsWindow) {
    let weak = ui.as_weak();
    ui.global::<AppTheme>()
        .on_titlebar_theme_changed(move |is_dark| {
            if let Some(window) = weak.upgrade()
                && !win32_titlebar::set_dark(DIALOG_TITLE, is_dark)
            {
                sync_titlebar_when_ready(window.as_weak(), TITLEBAR_TRIES);
            }
        });

    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(250), move || {
        if let Some(window) = weak.upgrade() {
            sync_titlebar_when_ready(window.as_weak(), TITLEBAR_TRIES);
        }
    });
}

/// The native window title `ui/settings.slint` gives the dialog.
const DIALOG_TITLE: &str = "Customize Avro Keyboard...";

/// How many times the native title bar sync retries while the window is created.
const TITLEBAR_TRIES: u8 = 20;

/// Applies the dialog's current theme to its native title bar, retrying until
/// the platform has created the window.
fn sync_titlebar_when_ready(weak: slint::Weak<SettingsWindow>, tries: u8) {
    let Some(ui) = weak.upgrade() else {
        return;
    };
    let is_dark = AppTheme::get(&ui).get_is_dark();
    let ok = win32_titlebar::set_dark(DIALOG_TITLE, is_dark);
    if ok || tries == 0 {
        return;
    }
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(200), move || {
        sync_titlebar_when_ready(weak, tries - 1);
    });
}

#[cfg(windows)]
mod win32_titlebar {
    //! The Win32 half: locate this process's dialog window and apply the light
    //! or dark window theme so the native title bar matches the dialog.

    use std::ffi::c_void;

    /// The Windows 10 20H1+ DWM attribute for a dark title bar.
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    /// The earlier Windows 10 attribute number for the same setting.
    const DWMWA_USE_IMMERSIVE_DARK_MODE_LEGACY: u32 = 19;
    /// The non-client activation message that makes the frame repaint.
    const WM_NCACTIVATE: u32 = 0x0086;

    /// A window whose PID and title match the dialog being themed.
    struct Search<'a> {
        /// The process whose windows are candidates.
        pid: u32,
        /// The title a candidate must carry.
        title: &'a str,
        /// The matching window handle, or 0 when none was found.
        found: isize,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumWindows(
            callback: Option<unsafe extern "system" fn(isize, isize) -> i32>,
            parameter: isize,
        ) -> i32;
        fn GetWindowTextW(window: isize, buffer: *mut u16, length: i32) -> i32;
        fn GetWindowThreadProcessId(window: isize, pid: *mut u32) -> u32;
        fn IsWindowVisible(window: isize) -> i32;
        fn SendMessageW(window: isize, message: u32, wparam: usize, lparam: isize) -> isize;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            window: isize,
            attribute: u32,
            value: *const c_void,
            value_size: u32,
        ) -> i32;
    }

    /// The callback `EnumWindows` drives: keep the first window of our process
    /// whose title is the dialog's.
    ///
    /// # Safety
    ///
    /// `parameter` must point at the live `Search` passed to `EnumWindows`.
    unsafe extern "system" fn visit(window: isize, parameter: isize) -> i32 {
        // SAFETY: the caller passes a live `&mut Search` and this callback runs
        // only during that call, on this thread.
        let search = unsafe { &mut *(parameter as *mut Search<'_>) };
        let mut pid = 0_u32;
        // SAFETY: a valid window handle and a live out-pointer.
        unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
        if pid != search.pid {
            return 1;
        }
        let mut buffer = [0_u16; 256];
        // SAFETY: the buffer is 256 wide and the length passed is its width.
        let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), 256) };
        let Ok(length) = usize::try_from(length) else {
            return 1;
        };
        if length == 0 {
            return 1;
        }
        if String::from_utf16_lossy(&buffer[..length]) == search.title {
            search.found = window;
            return 0;
        }
        1
    }

    /// Finds this process's dialog window by its title.
    fn find(title: &str) -> Option<isize> {
        // SAFETY: `GetCurrentProcessId` has no preconditions.
        let pid = unsafe { GetCurrentProcessId() };
        let mut search = Search {
            pid,
            title,
            found: 0,
        };
        // SAFETY: the callback and the `&mut Search` it receives both live for
        // the duration of the call.
        unsafe { EnumWindows(Some(visit), (&raw mut search) as isize) };
        (search.found != 0).then_some(search.found)
    }

    /// Applies `is_dark` to the native title bar of this process's dialog.
    ///
    /// Returns whether the dialog window was found and the attributes applied.
    pub(super) fn set_dark(title: &str, is_dark: bool) -> bool {
        let Some(window) = find(title) else {
            return false;
        };
        // SAFETY: `window` came from `EnumWindows`.
        if unsafe { IsWindowVisible(window) } == 0 {
            return false;
        }
        let dark = i32::from(is_dark);
        let size = std::mem::size_of::<i32>() as u32;
        // SAFETY: `window` came from `EnumWindows`, and `dark` is a live `BOOL`.
        let result = unsafe {
            DwmSetWindowAttribute(
                window,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                std::ptr::from_ref(&dark).cast::<c_void>(),
                size,
            )
        };
        let applied = if result == 0 {
            true
        } else {
            // SAFETY: as above; the legacy attribute number is the fallback for
            // older Windows 10 builds.
            unsafe {
                DwmSetWindowAttribute(
                    window,
                    DWMWA_USE_IMMERSIVE_DARK_MODE_LEGACY,
                    std::ptr::from_ref(&dark).cast::<c_void>(),
                    size,
                ) == 0
            }
        };
        // DWM updates the frame attributes without repainting the title bar
        // immediately. Toggling `WM_NCACTIVATE` forces the non-client frame to
        // redraw, and restoring the active state keeps the active/inactive shade.
        // SAFETY: `window` came from `EnumWindows`; the arguments are integers.
        let _ = unsafe { SendMessageW(window, WM_NCACTIVATE, 0, 0) };
        // SAFETY: as above.
        let _ = unsafe { SendMessageW(window, WM_NCACTIVATE, 1, 0) };
        applied
    }
}

#[cfg(not(windows))]
mod win32_titlebar {
    //! Every other platform: the title bar is the window manager's, so there is
    //! nothing to apply.

    /// See the Windows implementation; true means there is nothing left to retry.
    pub(super) fn set_dark(_title: &str, _is_dark: bool) -> bool {
        true
    }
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
