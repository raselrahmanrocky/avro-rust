//! The floating Top Bar, as a runnable window (`docs/DECISIONS.md` R-D46).
//!
//! ```text
//! cargo run -p avro-ui --features topbar --bin avro-topbar
//! ```
//!
//! It needs the `topbar` feature because a shell that only blits the candidate
//! card must not link a windowing toolkit. The binary is a demo and a manual
//! check of the bar: it prints what each control reports and leaves the engine
//! to a real shell.
//!
//! `--report-menus` prints the layout menu's geometry without opening a window,
//! which is how the numbers the `.slint` file computes can be checked on a
//! machine with no display.

use std::rc::Rc;

use avro_ui::topbar::AvroTopBarController;
#[cfg(feature = "settings")]
use slint::ComponentHandle as _;

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|flag| flag == "--report-menus") {
        report_menus();
        return Ok(());
    }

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

    // `--open-settings [page]` opens the Options dialog at startup. The menu is
    // still the real way in; this is how a demo run can be looked at without
    // finding the bar's gear first.
    #[cfg(feature = "settings")]
    let open_settings = open_settings_page(&args);

    // The Options dialog owns the options, and the Tools menu is a second way to
    // change them (R-D50). The window is kept for the whole run: the menu opens
    // it, applies it and closes it with its own buttons.
    #[cfg(feature = "settings")]
    let dialog = avro_ui::shell::attach(&controller, avro_ui::topbar::settings_file())?;

    #[cfg(feature = "settings")]
    if let Some(page) = open_settings {
        dialog.set_active_tab(page);
        dialog.show()?;
    }

    #[cfg(feature = "settings")]
    avro_ui::shell::bind_session(&controller, &dialog, avro_ui::topbar::settings_file());
    #[cfg(not(feature = "settings"))]
    bind_session(&controller);

    controller.bind_launchers(
        || println!("Layout Viewer"),
        || println!("Avro Mouse"),
        || println!("Web"),
        || println!("Help"),
        || println!("Locate Keyboard Layout"),
    );

    #[cfg(not(feature = "settings"))]
    controller.bind_menu_commands(|command| println!("Menu => {command}"));
    controller.bind_tray(|| println!("Jump to system tray"));

    controller.run()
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
    // proves the two agree: a row is 22 px and the panel adds a 1 px rule and
    // 6 px of padding.
    let row = 22_u32;
    let groups = u32::from(!bangla.is_empty()) + u32::from(!other.is_empty());
    let rows = 3 + groups;
    println!("avro-topbar --report-menus");
    println!(
        "  layout menu: {rows} rows, height {} px, width 262 px",
        rows * row + 1 + 6,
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

/// Prints what the bar reports, when no Options dialog is built in.
///
/// With the dialog on (`shell::bind_session`) the two events that are also
/// options are written to the settings file instead of only printed.
#[cfg(not(feature = "settings"))]
fn bind_session(controller: &Rc<AvroTopBarController>) {
    controller.bind_session_callbacks(
        |is_bangla| {
            println!("Mode => {}", if is_bangla { "Bangla" } else { "English" });
        },
        |layout| println!("Layout => {layout}"),
        |unicode| {
            println!("Output => {}", if unicode { "Unicode" } else { "ANSI" });
        },
        |ignore_caps| println!("Ignore CapsLock => {ignore_caps}"),
    );
}
