//! The floating Top Bar, as a runnable window (`docs/DECISIONS.md` R-D46).
//!
//! ```text
//! cargo run -p avro-ui --features topbar,settings --bin avro-topbar
//! ```
//!
//! It needs the `topbar` feature because a shell that only blits the candidate
//! card must not link a windowing toolkit. With the `settings` feature the
//! Options dialog, shared settings file and global hotkeys are attached; without
//! it the bar still runs with an in-memory copy of the same options and saves
//! them to the shell's settings file.
//!
//! `--report-menus` prints the layout menu's geometry without opening a window,
//! which is how the numbers the `.slint` file computes can be checked on a
//! machine with no display.

use std::rc::Rc;

use avro_ui::topbar::AvroTopBarController;

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|flag| flag == "--report-menus") {
        report_menus();
        return Ok(());
    }

    fresh_window_surfaces();

    let controller = Rc::new(AvroTopBarController::new()?);

    // `AVRO_MENU=<menu>[:<submenu>]` opens a menu at startup. It is a
    // development seam, never written and never a preference: a popup can only
    // be seen by opening it, and a synthetic click cannot reach a window
    // manager's event loop, so this is how the menus are inspected.
    if let Some(spec) = std::env::var_os("AVRO_MENU") {
        let spec = spec.to_string_lossy().into_owned();
        let mut parts = spec.split(':');
        if let Some(menu) = parts.next().and_then(|value| value.parse::<i32>().ok()) {
            controller.window().set_open_menu(menu);
            if let Some(submenu) = parts.next().and_then(|value| value.parse::<i32>().ok()) {
                controller.window().set_submenu(submenu);
            }
        }
    }

    // The saved options drive what happens at startup: the Windows Run entry,
    // the splash, the tray mode and the ANSI warning.
    let path = avro_ui::topbar::settings_file();
    let startup = path
        .as_deref()
        .map(avro_ui::settings_file::load)
        .unwrap_or_default();
    avro_ui::system_settings::apply(&startup);

    // `--open-settings [page]` opens the Options dialog at startup. The menu is
    // still the real way in; this is how a demo run can be looked at without
    // finding the bar's gear first.
    #[cfg(feature = "settings")]
    let open_settings = open_settings_page(&args);

    // The Options dialog owns the options, and the Tools menu is a second way to
    // change them (R-D50). The window is kept for the whole run: the menu opens
    // it, applies it and closes it with its own buttons.
    #[cfg(feature = "settings")]
    let dialog = avro_ui::shell::attach(&controller, path.clone())?;

    #[cfg(feature = "settings")]
    if let Some(page) = open_settings {
        dialog.set_active_tab(page);
        avro_ui::settings::show(&dialog)?;
    }

    #[cfg(feature = "settings")]
    avro_ui::shell::bind_session(&controller, &dialog, path.clone());

    #[cfg(feature = "settings")]
    if startup.output_as_ansi
        && startup.show_ansi_warning
        && !avro_ui::external::confirm(
            avro_ui::shell_options::ANSI_WARNING_TITLE,
            avro_ui::shell_options::ANSI_WARNING_TEXT,
        )
    {
        let mut fixed = startup.clone();
        fixed.output_as_ansi = false;
        if let Some(path) = &path {
            let _ = avro_ui::settings_file::save(path, &fixed);
        }
        avro_ui::settings::apply(&dialog, &fixed);
        controller.apply_options(&fixed);
    }

    #[cfg(not(feature = "settings"))]
    bind_standalone(&controller);

    // The tray icon backs "Minimize to the System Tray", "Jump to system tray"
    // and "At startup, run as System tray icon".
    let show_bar = Rc::downgrade(&controller);
    let tray = avro_ui::tray::install(
        move || {
            if let Some(bar) = show_bar.upgrade() {
                bar.show_bar();
            }
        },
        || {
            let _ = slint::quit_event_loop();
        },
    );

    let start_in_tray = tray.is_some()
        && match startup.startup_run_mode {
            1 => true,
            2 => path
                .as_deref()
                .is_some_and(|file| !avro_ui::settings_file::load_last_ui_bar(file)),
            _ => false,
        };
    if start_in_tray {
        controller.hide_to_tray();
    }

    controller.bind_launchers(
        || avro_ui::external::launch_tool(avro_ui::external::TOOL_LAYOUT_VIEWER),
        || avro_ui::external::launch_tool(avro_ui::external::TOOL_AVRO_MOUSE),
        || {
            let _ = avro_ui::external::open_target(avro_ui::shell_options::URL_OMICRONLAB);
        },
        || {
            let _ = avro_ui::external::open_target(avro_ui::shell_options::URL_TELEGRAM);
        },
        || avro_ui::external::launch_tool("Locate Keyboard Layout"),
    );
    let tray_bar = Rc::downgrade(&controller);
    controller.bind_tray(move || {
        if let Some(bar) = tray_bar.upgrade() {
            bar.hide_to_tray();
        }
    });

    // The splash timer starts when the window is created, so it opens right
    // before the event loop: the whole splash duration is then visible.
    if startup.show_splash_at_startup {
        avro_ui::splash::show();
    }
    let result = if start_in_tray {
        controller.run_hidden()
    } else {
        controller.run()
    };
    drop(tray);
    result
}

/// Makes every window start its next show with a fresh drawing surface.
///
/// The software renderer keeps a cache of what it has already painted and only
/// repaints the parts that changed. That cache survives a hide, but Windows
/// does not: a hidden window's pixels are thrown away, so a window that is
/// shown again comes back with nothing but the stale cache — a blank white
/// window. Slint's own answer to this is to throw the native window away when
/// it is hidden, which is what this switch asks the backend to do; the next
/// show then starts from an empty surface and is painted in full.
///
/// The window that comes back is a new native window, so the app's own window
/// customisations (the bar's alpha and its emblem cursor) are applied again
/// when it is shown.
fn fresh_window_surfaces() {
    // SAFETY: no thread has been started yet, so nothing else can read the
    // environment while it is written.
    unsafe { std::env::set_var("SLINT_DESTROY_WINDOW_ON_HIDE", "1") };
}

/// Runs the bar without the Options dialog feature: the same menu commands
/// update an in-memory record and the settings file, and the hotkeys work.
#[cfg(not(feature = "settings"))]
fn bind_standalone(controller: &Rc<AvroTopBarController>) {
    use std::cell::RefCell;

    use avro_ui::settings_file::{self, AvroSettingsState};
    use avro_ui::shell_options::{self, Command};

    let options = Rc::new(RefCell::new(AvroSettingsState::default()));
    let path = avro_ui::topbar::settings_file();
    if let Some(path) = &path {
        *options.borrow_mut() = settings_file::load(path);
        let encoding = settings_file::load_ansi_encoding(path);
        controller
            .window()
            .set_ansi_encoding(i32::try_from(encoding).unwrap_or(0));
    }
    {
        let mut loaded = options.borrow_mut();
        if loaded.output_as_ansi
            && loaded.show_ansi_warning
            && !avro_ui::external::confirm(
                avro_ui::shell_options::ANSI_WARNING_TITLE,
                avro_ui::shell_options::ANSI_WARNING_TEXT,
            )
        {
            loaded.output_as_ansi = false;
            if let Some(path) = &path {
                let _ = settings_file::save(path, &loaded);
            }
        }
    }
    controller.apply_options(&options.borrow());

    let locale_options = Rc::clone(&options);
    let output_bar = Rc::clone(controller);
    controller.bind_session_callbacks(
        move |is_bangla| {
            println!("Mode => {}", if is_bangla { "Bangla" } else { "English" });
            let options = locale_options.borrow();
            let _ = avro_ui::system_settings::switch_input_locale(
                options.auto_change_input_locale,
                options.bangla_locale,
                is_bangla,
            );
        },
        |layout| println!("Layout => {layout}"),
        {
            let options = Rc::clone(&options);
            let path = path.clone();
            move |unicode| {
                println!("Output => {}", if unicode { "Unicode" } else { "ANSI" });
                let mut options = options.borrow_mut();
                let was_ansi = options.output_as_ansi;
                if !unicode
                    && !was_ansi
                    && options.show_ansi_warning
                    && !avro_ui::external::confirm(
                        avro_ui::shell_options::ANSI_WARNING_TITLE,
                        avro_ui::shell_options::ANSI_WARNING_TEXT,
                    )
                {
                    let snapshot = options.clone();
                    drop(options);
                    output_bar.apply_options(&snapshot);
                    return;
                }
                options.output_as_ansi = !unicode;
                if let Some(path) = &path {
                    let _ = settings_file::save(path, &options);
                }
            }
        },
        {
            let options = Rc::clone(&options);
            let path = path.clone();
            move |ignore_caps| {
                println!("Ignore CapsLock => {ignore_caps}");
                let mut options = options.borrow_mut();
                options.ignore_caps_lock = ignore_caps;
                if let Some(path) = &path {
                    let _ = settings_file::save(path, &options);
                }
            }
        },
    );

    {
        let bar = Rc::clone(controller);
        let options = Rc::clone(&options);
        let path = path.clone();
        controller.bind_menu_commands(move |label| {
            let command = {
                let mut options = options.borrow_mut();
                shell_options::menu_command(&label, &mut options)
            };
            match command {
                Command::Changed => {
                    let options = options.borrow();
                    bar.apply_options(&options);
                    if let Some(path) = &path {
                        let _ = settings_file::save(path, &options);
                    }
                }
                Command::OpensSettings(_) => {
                    avro_ui::external::notice(
                        "Avro Keyboard",
                        "The Options dialog is not included in this build. Build with --features topbar,settings.",
                    );
                }
                command => {
                    if !shell_options::run_common_command(command, &bar, path.as_deref()) {
                        println!("Menu => {label}");
                    }
                }
            }
        });
    }

    {
        let bar = Rc::clone(controller);
        let path = path.clone();
        controller.window().on_context_command(move |action, target, kind| {
            let command = shell_options::context_command(action.as_str(), target.as_str(), kind.as_str());
            match command {
                Command::OpensSettings(_) => {
                    avro_ui::external::notice(
                        "Avro Keyboard",
                        "The Options dialog is not included in this build. Build with --features topbar,settings.",
                    );
                }
                command => {
                    if !shell_options::run_common_command(command, &bar, path.as_deref()) {
                        match action.as_str() {
                            "Edit" => avro_ui::external::notice(
                                "Edit",
                                &format!("\"{target}\" cannot be edited in this build."),
                            ),
                            "Export" => avro_ui::external::notice(
                                "Export",
                                &format!("Exporting \"{target}\" is not included in this build."),
                            ),
                            "Read Description" => avro_ui::external::notice(
                                "Read Description",
                                &format!("{target}\n\nA Top Bar item."),
                            ),
                            "Delete" => avro_ui::external::notice(
                                "Delete",
                                &format!("Deleting \"{target}\" is not included in this build."),
                            ),
                            _ => println!("Context => {action}: {target}"),
                        }
                    }
                }
            }
        });
    }

    let weak_bar = Rc::downgrade(controller);
    let hotkey_options = Rc::clone(&options);
    let hotkey_path = path;
    let _ = avro_ui::topbar_hotkeys::install(move |action| {
        let Some(bar) = weak_bar.upgrade() else {
            return;
        };
        let mut options = hotkey_options.borrow_mut();
        if avro_ui::shell_options::run_hotkey_action(action, &bar, &mut options)
            && let Some(path) = &hotkey_path
        {
            let _ = settings_file::save(path, &options);
        }
    });
}

/// `--report-menus`: the layout menu's geometry, without a window.
///
/// The menu has no bitmap to inspect — it is drawn by the window — so this
/// prints the numbers the `.slint` file computes: the panel's rows and height,
/// and the two submenus' sizes.
fn report_menus() {
    let layouts = avro_ui::topbar::discover_layouts();
    let files = layouts.get(1..).unwrap_or_default();
    let (bangla, other) = avro_ui::topbar::group_layouts(files);
    // The `.slint` file's formula, restated here because this report is what
    // proves the two agree: a row is 22 px and the panel adds a 6 px rule and
    // 6 px of padding.
    let row = 22_u32;
    let groups = u32::from(!bangla.is_empty()) + u32::from(!other.is_empty());
    let rows = 3 + groups;
    println!("avro-topbar --report-menus");
    println!(
        "  layout menu: {rows} rows, height {} px, width 240 px",
        rows * row + 12,
    );
    println!(
        "    row 1            {:<40}",
        layouts.first().map_or("-", String::as_str)
    );
    if !bangla.is_empty() {
        println!(
            "    row 2            Bangla Layouts ▸ ({} entries, submenu height {} px)",
            bangla.len(),
            bangla.len() as u32 * row + 6,
        );
    }
    if !other.is_empty() {
        println!(
            "    row 3            Other Layouts ▸ ({} entries, submenu height {} px)",
            other.len(),
            other.len() as u32 * row + 6,
        );
    }
    for (name, group) in [("Bangla Layouts", &bangla), ("Other Layouts", &other)] {
        if group.is_empty() {
            continue;
        }
        println!("  {name}:");
        for entry in group {
            println!("    {entry}");
        }
    }
}

/// The page `--open-settings [page]` asked for, if the flag is present.
///
/// No page means General; a page outside the seven is clamped rather than
/// refused, because this flag only exists to open a demo window.
#[cfg(feature = "settings")]
fn open_settings_page(args: &[String]) -> Option<i32> {
    let at = args
        .iter()
        .position(|argument| argument == "--open-settings")?;
    let page = args
        .get(at + 1)
        .and_then(|value| value.parse::<i32>().ok())
        .unwrap_or_default();
    Some(page.clamp(0, 6))
}
