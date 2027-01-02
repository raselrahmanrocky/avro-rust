//! A running Top Bar with an on-demand Options dialog.
//!
//! The bar and the Tools menu change one in-memory options record and write it
//! to the settings file; the 7-tab Settings dialog is created only when the
//! user opens it and dropped again after it closes. Nothing polls: Apply
//! writes the file and pushes the state into the bar, and a Tools menu switch
//! or global hotkey changes the same record.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use avro_config::InputEnginePreference;
use slint::ComponentHandle as _;

use crate::settings::{self, SettingsWindow};
use crate::settings_file::{self, AvroSettingsState};
use crate::shell_options::{self, Command};
use crate::topbar::AvroTopBarController;
use crate::topbar_hotkeys;

macro_rules! trace {
    ($($arg:tt)*) => {{
        if std::env::var_os("AVRO_TRACE").is_some() {
            use std::io::Write as _;
            let _ = writeln!(std::io::stdout(), $($arg)*);
        }
    }};
}

/// The Top Bar host, its shared options state and the lazy Settings dialog.
pub struct Shell {
    bar: Rc<AvroTopBarController>,
    path: Option<PathBuf>,
    desktop: bool,
    options: RefCell<AvroSettingsState>,
    dialog: RefCell<Option<SettingsWindow>>,
}

/// Waits until `target` is the foreground application, then applies the bar's
/// mode to it; background language requests are reverted when Windows later
/// activates the window.
fn wait_locale_target(weak: std::rc::Weak<Shell>, target: isize, remaining: u8) {
    if remaining == 0 {
        return;
    }
    let next = weak.clone();
    slint::Timer::single_shot(Duration::from_millis(100), move || {
        let Some(shell) = weak.upgrade() else {
            return;
        };
        let options = shell.options();
        if !options.auto_change_input_locale {
            return;
        }
        if crate::window_mode::foreground_app_window() == target {
            shell.sync_windows_profile_if_available();
            return;
        }
        wait_locale_target(next, target, remaining - 1);
    });
}

impl Shell {
    /// Creates the shared state, wires the bar menus, context menu, global
    /// hotkeys and session callbacks, and applies the saved options.
    ///
    /// The Settings window itself is not created until
    /// [`Shell::open_settings`].
    ///
    /// # Errors
    ///
    /// When the bar cannot be configured.
    pub fn new(
        controller: &Rc<AvroTopBarController>,
        path: Option<PathBuf>,
    ) -> Result<Rc<Self>, slint::PlatformError> {
        Self::new_inner(controller, path, true)
    }

    /// The same host, with `desktop` false for a headless test so it never
    /// writes the Windows `Run` entry.
    fn new_inner(
        controller: &Rc<AvroTopBarController>,
        path: Option<PathBuf>,
        desktop: bool,
    ) -> Result<Rc<Self>, slint::PlatformError> {
        let options = path.as_deref().map(settings_file::load).unwrap_or_default();
        controller.apply_options(&options);
        if let Some(path) = &path {
            let encoding = settings_file::load_ansi_encoding(path);
            controller
                .window()
                .set_ansi_encoding(i32::try_from(encoding).unwrap_or(0));
            let layout = settings_file::load_layout(path);
            controller.sync_layout(&layout.id, &layout.name);
        }

        let shell = Rc::new(Self {
            bar: Rc::clone(controller),
            path,
            desktop,
            options: RefCell::new(options),
            dialog: RefCell::new(None),
        });
        shell.refresh_ansi_encoding_menu();
        shell.bind_shell_callbacks();
        shell.bind_session_callbacks();
        shell.bind_window_state_restore();
        if desktop {
            shell.bar.start_ipc_sync();
        }
        Ok(shell)
    }

    /// The current options record.
    #[must_use]
    pub fn options(&self) -> AvroSettingsState {
        self.options.borrow().clone()
    }

    /// Whether the Settings window is currently alive.
    #[must_use]
    pub fn is_settings_open(&self) -> bool {
        self.dialog.borrow().is_some()
    }

    /// Runs `f` with the live Settings window, if it is open.
    pub fn with_settings<R>(&self, f: impl FnOnce(&SettingsWindow) -> R) -> Option<R> {
        let ui = self.dialog_handle()?;
        Some(f(&ui))
    }

    /// Upgrades the live dialog through a weak handle, so no borrow of the
    /// dialog cell is held while a Slint callback may close it.
    fn dialog_handle(&self) -> Option<SettingsWindow> {
        let weak = self.dialog.borrow().as_ref().map(|ui| ui.as_weak());
        weak.and_then(|ui| ui.upgrade())
    }

    /// Shows the Settings window, creating it on first use.
    ///
    /// # Errors
    ///
    /// When the dialog window cannot be created or shown.
    pub fn open_settings(self: &Rc<Self>, page: i32) -> Result<(), slint::PlatformError> {
        if let Some(ui) = self.dialog_handle() {
            ui.set_active_tab(page);
            return settings::show(&ui);
        }
        crate::window_mode::observe_foreground();

        let ui = SettingsWindow::new()?;
        ui.set_native_chrome(true);
        let options = self.options.borrow().clone();
        settings::apply(&ui, &options);
        ui.set_active_tab(page);

        let applied = Rc::downgrade(self);
        let closed = Rc::downgrade(self);
        settings::bind_settings_with_close(
            &ui,
            self.path.clone(),
            move |mut options| {
                let Some(shell) = applied.upgrade() else {
                    return;
                };
                let mut reverted = false;
                if shell.bar.window().get_output_unicode()
                    && options.output_as_ansi
                    && !shell_options::confirm_ansi_switch(&options)
                {
                    options.output_as_ansi = false;
                    reverted = true;
                }
                if shell.desktop {
                    crate::system_settings::apply(&options);
                }
                // Applies the input-engine preference (TSF reconciliation and
                // hook start/stop) as well as the bar and dialog state.
                shell.apply_options_state(&options);
                if shell.desktop && options.auto_change_input_locale {
                    shell.sync_windows_profile_if_available();
                }
                if reverted {
                    save(shell.path.as_deref(), &options);
                }
            },
            move || {
                if let Some(shell) = closed.upgrade() {
                    shell.close_dialog();
                    shell.sync_locale_after_dialog();
                }
            },
        );
        self.dialog.replace(Some(ui));
        let Some(dialog) = self.dialog_handle() else {
            return Ok(());
        };
        settings::show(&dialog)
    }

    /// Applies the bar's mode to the application that had the foreground when
    /// the Settings dialog was open, once that window is in front again.
    fn sync_locale_after_dialog(self: &Rc<Self>) {
        if !self.desktop || !self.options().auto_change_input_locale {
            return;
        }
        let target = crate::window_mode::last_app_window();
        if target == 0 {
            return;
        }
        wait_locale_target(Rc::downgrade(self), target, 20);
    }

    /// Hides and schedules the Settings window to be freed after its own
    /// callback has returned.
    fn close_dialog(&self) {
        if let Some(ui) = self.dialog.borrow_mut().take() {
            slint::Timer::single_shot(Duration::ZERO, move || {
                drop(ui);
                // The dialog's fonts, textures and tree were the heaviest
                // transient allocations in the process. Page them out once the
                // drop has actually happened, not while the Slint callback that
                // closed it is still on the stack.
                crate::memory::trim_process_memory();
            });
        }
    }

    /// Copies options into the shell record and the open dialog, if any, and
    /// applies the selected input engine.
    ///
    /// TSF profile reconciliation and the low-level hook lifecycle follow the
    /// saved preference here, so every path that changes options (Settings
    /// Apply/OK, the Tools menu, a hotkey and a per-window restore) routes the
    /// backends the same way. The backends are only touched on a desktop host;
    /// the headless test host has no real hook or TSF profiles to manage.
    fn apply_options_state(&self, options: &AvroSettingsState) {
        self.options.replace(options.clone());
        let ui = self.dialog_handle();
        if let Some(ui) = ui.as_ref() {
            settings::apply(ui, options);
        }
        self.bar.apply_options(options);
        #[cfg(windows)]
        if self.desktop {
            let _ =
                crate::input_engine::apply(options.engine_preference(), &options.enabled_profiles);
        }
    }

    /// The Windows profile the bar's mode maps to under the selected input
    /// engine and enabled-profile set.
    ///
    /// Hook-only never targets Avro's TSF profile: it keeps the native US
    /// keyboard selected so the hook remains the only typing backend and no TSF
    /// profile is enabled or activated. TSF-only maps the bar's mode through the
    /// shared profile table because its profile is force-enabled. Auto targets a
    /// TSF profile only while the user has it enabled; otherwise it falls back
    /// to the native US keyboard and the hook renders Bangla itself.
    fn locale_target_profile(&self, options: &AvroSettingsState) -> avro_ipc::WindowsProfileKind {
        match options.engine_preference() {
            InputEnginePreference::HookOnly => avro_ipc::WindowsProfileKind::SystemEnglish,
            InputEnginePreference::TsfOnly => self.bar.target_profile(),
            InputEnginePreference::Auto => {
                let target = self.bar.target_profile();
                if crate::tsf_lifecycle::kind_is_enabled(target, &options.enabled_profiles) {
                    target
                } else {
                    avro_ipc::WindowsProfileKind::SystemEnglish
                }
            }
        }
    }

    /// Switches Windows to the profile matching the bar's current state.
    ///
    /// The switch only happens when "Automatically change Input Locale with
    /// Keyboard Mode" is enabled. In TSF-only mode the Avro profile is enabled
    /// for this switch when needed, so the explicit Top Bar choice still works;
    /// hook-only and an Auto fallback stay on the native US keyboard.
    fn sync_windows_profile(&self) {
        if !self.desktop {
            return;
        }
        let options = self.options();
        if !options.auto_change_input_locale {
            return;
        }
        let profile = self.locale_target_profile(&options);
        if let Some(managed) = crate::tsf_lifecycle::AvroProfile::from_kind(profile) {
            if !managed.enabled_in(&options.enabled_profiles) {
                let _ = crate::tsf_lifecycle::enable_avro_profile(managed);
            }
        }
        self.bar.note_profile_switch(profile);
        let _ = crate::locale_sync::switch_windows_profile(profile);
    }

    /// Switches Windows when automatic locale switching is enabled, honouring
    /// the enabled-profile set through [`Self::locale_target_profile`].
    ///
    /// Unlike [`Self::sync_windows_profile`], this never enables a profile: Auto
    /// falls back to the native US keyboard when the TSF profile is not enabled,
    /// so a focus change cannot turn TSF on behind the preference's back.
    fn sync_windows_profile_if_available(&self) {
        if !self.desktop {
            return;
        }
        let options = self.options();
        if !options.auto_change_input_locale {
            return;
        }
        let profile = self.locale_target_profile(&options);
        self.bar.note_profile_switch(profile);
        let _ = crate::locale_sync::switch_windows_profile(profile);
    }

    /// Applies and persists options changed outside the dialog.
    fn commit_options(&self, options: AvroSettingsState) {
        self.apply_options_state(&options);
        if self.desktop {
            self.sync_windows_profile();
        }
        save(self.path.as_deref(), &options);
    }

    /// Wires the Top Bar menus, context menu and global hotkeys.
    fn bind_shell_callbacks(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let bar = Rc::clone(&self.bar);
        let path = self.path.clone();
        self.bar.bind_menu_commands(move |label| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            let mut options = shell.options();
            let was_ansi = options.output_as_ansi;
            match shell_options::menu_command(&label, &mut options) {
                Command::OpensSettings(page) => {
                    if let Err(error) = shell.open_settings(page) {
                        eprintln!("Settings dialog could not open: {error}");
                    }
                }
                Command::Changed => {
                    if !was_ansi
                        && options.output_as_ansi
                        && !shell_options::confirm_ansi_switch(&options)
                    {
                        options.output_as_ansi = false;
                    }
                    shell.commit_options(options);
                }
                Command::LayoutImport => shell.import_layout(),
                Command::AnsiImport => shell.import_ansi_mapping(),
                Command::SetAnsiEncoding(index) => {
                    let label = settings_file::ansi_encoding_menu_labels()
                        .get(index)
                        .cloned()
                        .unwrap_or(options.ansi_encoding);
                    shell.select_ansi_encoding(&label);
                }
                command => {
                    if !shell_options::run_common_command(command, &bar, path.as_deref()) {
                        trace!("Menu => {label}");
                    }
                }
            }
        });

        let weak = Rc::downgrade(self);
        let bar = Rc::clone(&self.bar);
        let path = self.path.clone();
        self.bar
            .window()
            .on_context_command(move |action, target, kind| {
                let Some(shell) = weak.upgrade() else {
                    return;
                };
                if kind.as_str() == "layout" {
                    match action.as_str() {
                        "Export" => {
                            shell.export_layout(target.as_str());
                            return;
                        }
                        "Delete" => {
                            shell.delete_layout(target.as_str());
                            return;
                        }
                        "Read Description" => {
                            let text = crate::layouts::find_by_label(target.as_str()).map_or_else(
                                || format!("{target}\n\nA keyboard layout."),
                                |entry| crate::layouts::describe(&entry),
                            );
                            crate::external::notice("Read Description", &text);
                            return;
                        }
                        _ => {}
                    }
                }
                let command =
                    shell_options::context_command(action.as_str(), target.as_str(), kind.as_str());
                match command {
                    Command::AnsiImport => {
                        shell.import_ansi_mapping();
                    }
                    Command::OpensSettings(page) => {
                        if let Err(error) = shell.open_settings(page) {
                            eprintln!("Settings dialog could not open: {error}");
                        }
                    }
                    command => {
                        if !shell_options::run_common_command(command, &bar, path.as_deref()) {
                            match action.as_str() {
                                "Edit" => crate::external::notice(
                                    "Edit",
                                    &format!("\"{target}\" cannot be edited in this build."),
                                ),
                                "Export" => crate::external::notice(
                                    "Export",
                                    &format!(
                                        "Exporting \"{target}\" is not included in this build."
                                    ),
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
                                    &format!(
                                        "Deleting \"{target}\" is not included in this build."
                                    ),
                                ),
                                _ => trace!("Context => {action}: {target}"),
                            }
                        }
                    }
                }
            });

        let weak = Rc::downgrade(self);
        let bar = Rc::clone(&self.bar);
        let _ = topbar_hotkeys::install(move |action| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            let before = shell.options();
            let switches_to_ansi = !before.output_as_ansi
                && matches!(
                    action,
                    crate::topbar_hotkeys::HotkeyAction::OutputToggle
                        | crate::topbar_hotkeys::HotkeyAction::AnsiMode
                );
            if switches_to_ansi && !shell_options::confirm_ansi_switch(&before) {
                return;
            }
            let mut options = before;
            if shell_options::run_hotkey_action(action, &bar, &mut options) {
                shell.commit_options(options);
            }
        });
    }

    /// Imports a `.avrolayout` or `.json` layout file into the layouts folder.
    fn import_layout(self: &Rc<Self>) {
        let Some(dir) = avro_config::default_layouts_dir() else {
            crate::external::notice(
                "Import Layout",
                "The layouts folder is not available on this system.",
            );
            return;
        };
        crate::layouts::ensure_defaults();
        let Some(source) = crate::file_dialog::open_layout(Some(&dir)) else {
            return;
        };
        let plan = match avro_config::plan_import(&source, &dir) {
            Ok(plan) => plan,
            Err(error) => {
                crate::external::notice(
                    "Import Layout",
                    &format!(
                        "\"{}\" is not a valid layout file.\n\n{error}",
                        source.display()
                    ),
                );
                return;
            }
        };
        if plan.destination.exists()
            && !crate::external::confirm(
                "Import Layout",
                &format!(
                    "A layout with this id already exists in the layouts folder:\n{}\n\nReplace it?",
                    plan.destination.display()
                ),
            )
        {
            return;
        }
        match avro_config::import_layout(&source, &dir) {
            Ok(record) => {
                self.bar.reload_layouts();
                crate::external::notice(
                    "Import Layout",
                    &format!(
                        "\"{}\" was imported into the layouts folder.\n\nSelect it from the Keyboard Layout menu.",
                        record.name
                    ),
                );
            }
            Err(error) => crate::external::notice(
                "Import Layout",
                &format!("The layout could not be imported.\n\n{error}"),
            ),
        }
    }

    /// Imports a `.json` ANSI mapping file into the profile's mappings folder
    /// and selects it.
    fn import_ansi_mapping(self: &Rc<Self>) {
        let Some(dir) = avro_config::ansi_mappings::default_ansi_mappings_dir() else {
            crate::external::notice(
                "Import Mapping",
                "The ANSI mappings folder is not available on this system.",
            );
            return;
        };
        let Some(source) = crate::file_dialog::open_ansi_mapping(Some(&dir)) else {
            return;
        };
        match avro_config::ansi_mappings::import_ansi_mapping(&source, &dir) {
            Ok(record) => {
                self.select_ansi_encoding(&record.label);
                self.refresh_ansi_encoding_menu();
                crate::external::notice(
                    "Import Mapping",
                    &format!(
                        "\"{}\" was imported into the ANSI mappings folder and selected.",
                        record.label
                    ),
                );
            }
            Err(error) => crate::external::notice(
                "Import Mapping",
                &format!("The mapping could not be imported.\n\n{error}"),
            ),
        }
    }

    /// Selects an ANSI encoding label: updates the shell's options, sets the
    /// Tools menu row and persists the choice so the hook and TSF sessions
    /// reload it.
    fn select_ansi_encoding(&self, label: &str) {
        let labels = crate::settings_file::ansi_encoding_menu_labels();
        let selected = labels
            .iter()
            .find(|entry| entry.eq_ignore_ascii_case(label.trim()))
            .cloned()
            .unwrap_or_else(|| label.trim().to_owned());
        let index = labels
            .iter()
            .position(|entry| entry.eq_ignore_ascii_case(&selected))
            .unwrap_or(0);
        let mut options = self.options();
        options.ansi_encoding = selected;
        self.bar
            .window()
            .set_ansi_encoding(i32::try_from(index).unwrap_or(0));
        if let Some(path) = &self.path {
            if let Err(error) =
                crate::settings_file::save_ansi_encoding_label(path, &options.ansi_encoding)
            {
                eprintln!("ANSI encoding was not saved to {}: {error}", path.display());
            }
        }
        self.apply_options_state(&options);
    }

    /// Refreshes the Tools menu's encoding rows with imported custom mappings.
    fn refresh_ansi_encoding_menu(&self) {
        let labels = crate::settings_file::ansi_encoding_menu_labels();
        let model: Vec<slint::SharedString> =
            labels.into_iter().map(slint::SharedString::from).collect();
        self.bar
            .window()
            .set_ansi_encodings(slint::ModelRc::new(std::rc::Rc::new(
                slint::VecModel::from(model),
            )));
    }

    /// Exports one layout from the layouts folder as `.avrolayout` or `.json`.
    fn export_layout(&self, label: &str) {
        let Some(entry) = crate::layouts::find_by_label(label) else {
            crate::external::notice(
                "Export Layout",
                &format!("\"{label}\" is not a layout in the menu."),
            );
            return;
        };
        if entry.slug == avro_core::dispatch::PHONETIC_LAYOUT_ID {
            crate::external::notice(
                "Export Layout",
                "The built-in phonetic engine has no layout file to export.",
            );
            return;
        }
        let Some(dir) = avro_config::default_layouts_dir() else {
            crate::external::notice(
                "Export Layout",
                "The layouts folder is not available on this system.",
            );
            return;
        };
        crate::layouts::ensure_defaults();
        let Some(record) = avro_config::record_by_slug(&dir, &entry.slug) else {
            crate::external::notice(
                "Export Layout",
                &format!("\"{label}\" has no layout file to export."),
            );
            return;
        };
        let suggested = format!("{}.avrolayout", record.slug);
        let Some(chosen) = crate::file_dialog::save_layout(Some(&dir), &suggested) else {
            return;
        };
        let destination = if avro_config::LayoutFormat::from_path(&chosen).is_none() {
            chosen.with_extension("avrolayout")
        } else {
            chosen
        };
        match avro_config::export_layout(&record.path, &destination) {
            Ok(info) => {
                let format = destination
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .unwrap_or("avrolayout");
                crate::external::notice(
                    "Export Layout",
                    &format!(
                        "\"{}\" was exported as .{format}:\n{}",
                        info.name,
                        destination.display()
                    ),
                );
            }
            Err(error) => crate::external::notice(
                "Export Layout",
                &format!("The layout could not be exported.\n\n{error}"),
            ),
        }
    }

    /// Deletes one layout file from the layouts folder.
    fn delete_layout(&self, label: &str) {
        let Some(entry) = crate::layouts::find_by_label(label) else {
            return;
        };
        if entry.slug == avro_core::dispatch::PHONETIC_LAYOUT_ID {
            crate::external::notice(
                "Delete Layout",
                "The built-in phonetic engine cannot be deleted.",
            );
            return;
        }
        let Some(dir) = avro_config::default_layouts_dir() else {
            crate::external::notice(
                "Delete Layout",
                "The layouts folder is not available on this system.",
            );
            return;
        };
        let Some(record) = avro_config::record_by_slug(&dir, &entry.slug) else {
            crate::external::notice(
                "Delete Layout",
                &format!("\"{label}\" is a compiled-in layout and cannot be deleted."),
            );
            return;
        };
        if !crate::external::confirm(
            "Delete Layout",
            &format!(
                "Delete \"{label}\" from the layouts folder?\n\n{}",
                record.path.display()
            ),
        ) {
            return;
        }
        match avro_config::remove_layout(&dir, &entry.slug) {
            Ok(()) => {
                self.bar.reload_layouts();
                if self.bar.state().active_layout == entry.label
                    && let Some(fallback) = crate::layouts::catalog().into_iter().next()
                {
                    self.bar.select_layout(&fallback.label);
                }
            }
            Err(error) => crate::external::notice(
                "Delete Layout",
                &format!("The layout could not be deleted.\n\n{error}"),
            ),
        }
    }

    /// Connects the Top Bar's session callbacks to the shared options record.
    fn bind_session_callbacks(self: &Rc<Self>) {
        let mode_shell = Rc::downgrade(self);
        let output_shell = Rc::downgrade(self);
        let caps_shell = Rc::downgrade(self);
        let path = self.path.clone();
        let layout_path = path.clone();
        let output_path = path.clone();
        let layout_shell = Rc::downgrade(self);
        self.bar.bind_session_callbacks(
            move |is_bangla| {
                trace!("Mode => {}", if is_bangla { "Bangla" } else { "English" });
                let Some(shell) = mode_shell.upgrade() else {
                    return;
                };
                shell.sync_windows_profile();
            },
            move |layout| {
                trace!("Layout => {layout}");
                let Some(entry) = crate::layouts::find_by_label(&layout) else {
                    return;
                };
                let Some(path) = layout_path.as_deref() else {
                    return;
                };
                let name = if entry.slug == avro_core::dispatch::PHONETIC_LAYOUT_ID {
                    String::from("Avro Phonetic")
                } else {
                    entry.label.clone()
                };
                if let Err(error) = settings_file::save_layout(path, &entry.slug, &name) {
                    eprintln!("Layout was not saved to {}: {error}", path.display());
                }
                if !layout_shell
                    .upgrade()
                    .as_ref()
                    .is_some_and(|shell| shell.bar.is_applying_remote())
                {
                    if let Some(shell) = layout_shell.upgrade() {
                        shell.sync_windows_profile();
                    }
                }
            },
            move |unicode| {
                trace!("Output => {}", if unicode { "Unicode" } else { "ANSI" });
                let Some(shell) = output_shell.upgrade() else {
                    return;
                };
                let mut options = shell.options();
                let was_ansi = options.output_as_ansi;
                if !unicode && !was_ansi && !shell_options::confirm_ansi_switch(&options) {
                    // Declined: put the bar's checkbox and state back.
                    shell.bar.apply_options(&options);
                    return;
                }
                options.output_as_ansi = !unicode;
                shell.apply_options_state(&options);
                shell.sync_windows_profile();
                save(output_path.as_deref(), &options);
            },
            move |ignore_caps| {
                trace!("Ignore CapsLock => {ignore_caps}");
                let Some(shell) = caps_shell.upgrade() else {
                    return;
                };
                let mut options = shell.options();
                options.ignore_caps_lock = ignore_caps;
                shell.apply_options_state(&options);
                save(path.as_deref(), &options);
            },
        );
    }

    /// Connects the Top Bar's foreground-window restore to the shared options,
    /// the hook/TSF settings file and the Windows input profile.
    fn bind_window_state_restore(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.bar.bind_window_state_restore(move |state| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            shell.apply_restored_window_state(&state);
        });
    }

    /// Applies a state restored for a newly focused application window.
    ///
    /// The output mode and ANSI encoding are written into the options and
    /// persisted when they changed, the layout is saved so the hook and TSF
    /// sessions reload it through the configuration version, and the Windows
    /// input profile is synchronized when automatic locale switching is on.
    fn apply_restored_window_state(&self, window: &crate::window_mode::WindowKeyboardState) {
        let mut options = self.options();
        let mut options_changed = false;
        let output_as_ansi = window.output_mode == avro_core::OutputMode::Ansi;
        if options.output_as_ansi != output_as_ansi {
            options.output_as_ansi = output_as_ansi;
            options_changed = true;
        }
        if !window.ansi_encoding.is_empty()
            && !options
                .ansi_encoding
                .eq_ignore_ascii_case(&window.ansi_encoding)
        {
            let labels = settings_file::ansi_encoding_menu_labels();
            if let Some(index) = labels
                .iter()
                .position(|label| label.eq_ignore_ascii_case(&window.ansi_encoding))
            {
                self.bar
                    .window()
                    .set_ansi_encoding(i32::try_from(index).unwrap_or(0));
            }
            options.ansi_encoding.clone_from(&window.ansi_encoding);
            options_changed = true;
        }
        if options_changed {
            self.apply_options_state(&options);
            save(self.path.as_deref(), &options);
        }
        if let Some(path) = self.path.as_deref()
            && let Some(entry) = crate::layouts::find_by_label(&window.layout_name)
        {
            let name = if entry.slug == avro_core::dispatch::PHONETIC_LAYOUT_ID {
                String::from("Avro Phonetic")
            } else {
                entry.label.clone()
            };
            let saved = settings_file::load_layout(path);
            if saved.id != entry.slug || saved.name != name {
                if let Err(error) = settings_file::save_layout(path, &entry.slug, &name) {
                    eprintln!("Layout was not saved to {}: {error}", path.display());
                }
            }
        }
        self.sync_windows_profile();
    }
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
    use crate::topbar_state::TopBarState;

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
        let shell =
            Shell::new_inner(&bar, Some(path.clone()), false).expect("a shell with no display");
        assert!(!shell.is_settings_open(), "the dialog starts unloaded");

        assert!(bar.window().get_suggestion_dictionary());
        bar.window()
            .invoke_menu_command(String::from("Character mode").into());
        assert!(bar.window().get_suggestion_character());
        assert_eq!(shell.options().phonetic_suggestion_mode, 1);
        assert_eq!(
            settings_file::load(&path).phonetic_suggestion_mode,
            1,
            "the menu did not write the settings file",
        );

        // The missing Avro menu switches are wired to the same record.
        bar.window()
            .invoke_menu_command(String::from("Automatically fix Chandrabindu position").into());
        assert!(!bar.window().get_auto_fix_chandra());
        assert!(!shell.options().auto_fix_chandra_position);
        assert!(!settings_file::load(&path).auto_fix_chandra_position);

        // A menu entry that opens Settings creates the dialog on demand.
        bar.window()
            .invoke_menu_command(String::from("Fixed Keyboard Layout Options").into());
        assert!(shell.is_settings_open());
        assert_eq!(
            shell.with_settings(|ui| ui.get_active_tab()),
            Some(shell_options::FIXED)
        );

        bar.window()
            .invoke_menu_command(String::from("Edit/Import Auto Correct entries...").into());
        assert_eq!(
            shell.with_settings(|ui| ui.get_active_tab()),
            Some(shell_options::PHONETIC)
        );

        shell
            .with_settings(|ui| {
                let mut options = settings::collect(ui);
                options.ignore_caps_lock = false;
                settings::apply(ui, &options);
                options
            })
            .expect("dialog open");
        assert!(bar.window().get_ignore_capslock());
        bar.window()
            .invoke_menu_command(String::from("Ignore Caps Lock for Bangla typing").into());
        assert!(!bar.window().get_ignore_capslock());

        // Transparency reaches the bar as the dialog's 0-255 level directly.
        let mut options = shell.options();
        options.semi_transparent = true;
        options.transparency_level = 120.0;
        shell.commit_options(options);
        assert_eq!(
            shell.with_settings(|ui| settings::collect(ui).transparency_level),
            Some(120.0)
        );
        assert_eq!(bar.window().get_transparency_level(), 120);
        assert!(bar.window().get_semi_transparent());

        // Capturing a hotkey writes the dialog field; the field stops capturing
        // on every outcome; Esc restores the value from before capture; a
        // conflict asks, and Yes clears the other field.
        shell
            .with_settings(|ui| {
                ui.set_capturing_hotkey(1);
                settings::apply_capture_commit(ui, 1, "F12", "None", |_, _| true);
                assert_eq!(settings::collect(ui).hotkey_mode_switch, "F12");
                assert_eq!(ui.get_capturing_hotkey(), 0);
                ui.set_capturing_hotkey(2);
                settings::apply_capture_commit(ui, 2, "F12", "None", |_, _| false);
                let collected = settings::collect(ui);
                assert_eq!(collected.hotkey_output_toggle, "F8");
                assert_eq!(collected.hotkey_mode_switch, "F12");
                assert_eq!(ui.get_capturing_hotkey(), 0);
                ui.set_capturing_hotkey(2);
                settings::apply_capture_commit(ui, 2, "F12", "None", |new, name| {
                    assert_eq!(new, "F12");
                    assert_eq!(name, "Keyboard Mode Switch");
                    true
                });
                let collected = settings::collect(ui);
                assert_eq!(collected.hotkey_output_toggle, "F12");
                assert_eq!(collected.hotkey_mode_switch, "");
                assert_eq!(ui.get_capturing_hotkey(), 0);
                ui.set_capturing_hotkey(3);
                settings::apply_capture_commit(ui, 3, "F5", "F7", |_, _| true);
                assert_eq!(settings::collect(ui).hotkey_spell_checker, "F5");
                assert_eq!(ui.get_capturing_hotkey(), 0);
                ui.set_capturing_hotkey(3);
                settings::apply_capture_commit(ui, 3, "", "F7", |_, _| true);
                assert_eq!(settings::collect(ui).hotkey_spell_checker, "F7");
                assert_eq!(ui.get_capturing_hotkey(), 0);

                // Applying saves the captured hotkeys and reports it.
                ui.invoke_apply_settings();
                assert_eq!(ui.get_status_text(), "Settings saved.");
            })
            .expect("dialog open");
        let saved = settings_file::load(&path);
        assert_eq!(saved.hotkey_output_toggle, "F12");
        assert_eq!(saved.hotkey_mode_switch, "");
        assert_eq!(shell.options().hotkey_output_toggle, "F12");
        assert_eq!(shell.options().hotkey_mode_switch, "");

        // The menu shortcuts show the configured text when the option is on.
        bar.window()
            .invoke_menu_command(String::from("Options...").into());
        assert_eq!(
            shell.with_settings(|ui| ui.get_active_tab()),
            Some(shell_options::GENERAL)
        );

        // A global hotkey action changes the same record and the bar.
        let mut options = shell.options();
        options.output_as_ansi = false;
        assert!(shell_options::run_hotkey_action(
            crate::topbar_hotkeys::HotkeyAction::AnsiMode,
            &bar,
            &mut options,
        ));
        assert!(options.output_as_ansi);
        assert!(!bar.window().get_output_unicode());
        assert!(bar.state().is_bangla);
        assert_eq!(bar.window().get_mode_label(), "ANSI");

        assert!(shell_options::run_hotkey_action(
            crate::topbar_hotkeys::HotkeyAction::AnsiMode,
            &bar,
            &mut options,
        ));
        assert!(!bar.state().is_bangla);
        assert_eq!(bar.window().get_mode_label(), "English");

        assert!(shell_options::run_hotkey_action(
            crate::topbar_hotkeys::HotkeyAction::UnicodeMode,
            &bar,
            &mut options,
        ));
        assert!(!options.output_as_ansi);
        assert!(bar.window().get_output_unicode());
        assert!(bar.state().is_bangla);
        assert_eq!(bar.window().get_mode_label(), "বাংলা");

        assert!(shell_options::run_hotkey_action(
            crate::topbar_hotkeys::HotkeyAction::UnicodeMode,
            &bar,
            &mut options,
        ));
        assert!(!bar.state().is_bangla);
        assert_eq!(bar.window().get_mode_label(), "English");

        assert!(shell_options::run_hotkey_action(
            crate::topbar_hotkeys::HotkeyAction::AnsiMode,
            &bar,
            &mut options,
        ));
        assert!(!bar.window().get_output_unicode());
        assert!(bar.state().is_bangla);
        assert_eq!(bar.window().get_mode_label(), "ANSI");

        // Selecting an ANSI encoding row updates the check mark and is saved.
        // The rows are discovered from the local mapping folders: on a clean
        // machine that is the single compiled "Default" fallback.
        let ansi_labels = settings_file::ansi_encoding_menu_labels();
        assert!(
            !ansi_labels.is_empty(),
            "the menu always has at least Default"
        );
        let chosen = ansi_labels.len() - 1;
        bar.window()
            .invoke_menu_command(ansi_labels[chosen].clone().into());
        assert_eq!(bar.window().get_ansi_encoding(), chosen as i32);
        assert_eq!(settings_file::load_ansi_encoding(&path), chosen);
        let chosen_label = ansi_labels[chosen].clone();
        assert_eq!(settings_file::load_ansi_encoding_label(&path), chosen_label);
        assert_eq!(shell.options().ansi_encoding, chosen_label);
        let menu_state = crate::tools_menu::menu_state(&shell.options());
        assert_eq!(menu_state.checked_encoding, chosen);
        assert_eq!(menu_state.checked_label(), Some(chosen_label));
        assert_eq!(
            crate::native_menu::active_encoding_icon(menu_state.checked_encoding),
            crate::native_menu::ENCODING_ICONS[chosen]
        );

        // Picking a layout in the Top Bar menu updates the bar and persists the
        // slug the hook and TSF hot-reload into their sessions.
        bar.select_layout("Bijoy Layout");
        assert_eq!(bar.window().get_active_layout(), "Bijoy Layout");
        let choice = settings_file::load_layout(&path);
        assert_eq!(choice.id, "bijoy-layout");
        assert_eq!(choice.name, "Bijoy Layout");
        let mut restored = TopBarState::new();
        restored.select_layout_id(&choice.id, &choice.name);
        assert_eq!(restored.active_layout, "Bijoy Layout");

        // Cancel throws away unapplied edits, releases capture and drops the
        // dialog; opening Settings again shows the saved values.
        let original_preview = shell.options().show_preview_window;
        shell
            .with_settings(|ui| {
                let mut unsaved = settings::collect(ui);
                unsaved.show_preview_window = !original_preview;
                settings::apply(ui, &unsaved);
                ui.set_capturing_hotkey(3);
                ui.invoke_cancel_clicked();
            })
            .expect("dialog open");
        assert!(!shell.is_settings_open(), "Cancel must release the dialog");
        assert_eq!(shell.options().show_preview_window, original_preview);
        shell.open_settings(0).expect("dialog reopens");
        shell
            .with_settings(|ui| {
                assert_eq!(settings::collect(ui).show_preview_window, original_preview);
                assert_eq!(ui.get_capturing_hotkey(), 0);
                ui.invoke_ok_clicked();
            })
            .expect("dialog open");
        assert!(
            !shell.is_settings_open(),
            "Ok must release the dialog as well"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
