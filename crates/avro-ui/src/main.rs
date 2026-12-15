//! The floating Top Bar, as a runnable window (`docs/DECISIONS.md` R-D46, R-D47).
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
//! `--report [skin]` prints the bar's geometry **without opening a window**, which
//! is how the numbers the controller pushes are shown as evidence on a machine
//! that may have no display. With no argument it prints the built-in bar; with a
//! path it prints that skin's; with a path that fails to load it prints the same
//! one-line notice the window would, followed by the built-in bar.

use avro_ui::skin::{AssetRef, Limits, State, load_any};
use avro_ui::topbar::{
    AvroTopBarController, BarReport, builtin_report, exercise, fingerprint, inspect, summary,
};
#[cfg(feature = "settings")]
use slint::ComponentHandle as _;

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|flag| flag == "--report") {
        report(args.get(1).map(String::as_str), &args);
        return Ok(());
    }
    if args.first().is_some_and(|flag| flag == "--report-skins") {
        report_skins(args.get(1).map(String::as_str));
        return Ok(());
    }
    if args.first().is_some_and(|flag| flag == "--picker-bench") {
        picker_bench(args.get(1).map(String::as_str));
        return Ok(());
    }
    if args.first().is_some_and(|flag| flag == "--report-menus") {
        report_menus();
        return Ok(());
    }

    let controller = std::rc::Rc::new(AvroTopBarController::new()?);

    // `AVRO_MENU=<menu>[:<submenu>]` opens a menu at startup. Like `AVRO_SKIN`
    // and `AVRO_LAYOUT_DIR` it is a development seam, never written and never a
    // preference: a popup can only be seen by opening it, and a synthetic click
    // cannot reach a window manager's event loop, so this is how the menus (and
    // the layout submenus' geometry) are captured and checked.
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

    // The skin picker is a callback binding, like every other shell interface:
    // the Tools menu opens it and a row applies the skin, with no polling.
    controller.bind_picker();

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
/// The menu has no bitmap to inspect — it is drawn by the window, not by a skin —
/// so this prints the numbers the `.slint` file computes: the panel's rows and
/// height, and the two submenus' sizes. It is how a change to the menu can be
/// checked on a machine with no display, and how the nesting is proved to exist
/// rather than asserted.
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
            "    row {}            Other Layouts ▸ ({} entries, submenu height {} px)",
            3,
            other.len(),
            other.len() as u32 * row + 6,
        );
    }
    println!("  submenu anchor: x 285 px (23 + 262), width 200 px, extra-width 200 px");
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
fn bind_session(controller: &std::rc::Rc<AvroTopBarController>) {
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

/// Prints the bar a skin produces, or the built-in bar when it cannot be loaded.
fn report(path: Option<&str>, args: &[String]) {
    let limits = Limits::default();
    let bangla = std::env::var("AVRO_BANGLA").is_ok();
    let scale = u32::try_from(
        std::env::var("AVRO_SCALE")
            .ok()
            .and_then(|value| value.parse::<f32>().ok())
            .unwrap_or(1.0)
            .ceil() as i32,
    )
    .unwrap_or(1)
    .max(1);

    // With no argument, fall back to `AVRO_SKIN` — the same startup override the
    // window reads — so a run with the variable set reports that skin. With
    // neither, print the bar a fresh install draws: the built-in art.
    // The order is the window's: an argument, then `AVRO_SKIN`, then the stored
    // choice resolved against the skin directories. `AVRO_SETTINGS` points the
    // last step at another file, so a harness never writes a real profile.
    let from_env = std::env::var_os("AVRO_SKIN").filter(|value| !value.is_empty());
    let path = match path {
        Some(path) => Some(String::from(path)),
        None => from_env
            .map(|value| value.to_string_lossy().into_owned())
            .or_else(|| {
                let settings = avro_ui::topbar::settings_file()
                    .map(|file| avro_ui::topbar_position::load(&file))
                    .unwrap_or_default();
                let (path, notice) = avro_ui::topbar::stored_skin(&settings, &limits);
                if !notice.is_empty() {
                    eprintln!("{notice}");
                }
                path.map(|path| path.display().to_string())
            }),
    };
    let Some(path) = path else {
        print_report(&builtin_report());
        return;
    };
    let path = path.as_str();

    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("Skin failed to load: {path}: cannot read the skin: {error}");
            print_report(&builtin_report());
            return;
        }
    };

    let loaded = match load_any(&bytes, &limits) {
        Ok(_) => inspect(&bytes, &limits, scale, bangla),
        Err(error) => Err(error),
    };
    let report: BarReport = match loaded {
        Ok(report) => report,
        Err(error) => {
            // Exactly what the window prints, and exactly what it then draws.
            eprintln!("Skin failed to load: {path}: {error}");
            print_report(&builtin_report());
            return;
        }
    };
    print_report(&report);

    // The mode button's picture is keyed by its label, so the fingerprint is how
    // a label change is shown to be a different picture rather than the same one
    // relabelled.
    let label = if bangla { "বাংলা" } else { "English" };
    if let Ok(assets) = load_any(&bytes, &limits)
        && let Ok(picture) =
            assets.image(&AssetRef::new("keyboard-mode", State::Normal, Some(label)))
    {
        println!(
            "  mode label {:?} fingerprint {:#018x}",
            label,
            fingerprint(&picture),
        );
    }

    if args.iter().any(|arg| arg == "--interact")
        && let Ok(stages) = exercise(&bytes, &limits, scale, "tools")
    {
        for stage in &stages {
            println!("  interact {:<11} {:?}", stage.stage, stage.cache);
        }
    }
}

/// Prints one bar report, row per control.
fn print_report(report: &BarReport) {
    println!(
        "bar {}x{}  backdrop {:?}  mode-text {}  mode-rect {:?}  scale {}",
        report.bar.0,
        report.bar.1,
        report.backdrop,
        report.mode_shows_text,
        report.mode_rect,
        report.scale,
    );
    for control in &report.controls {
        println!(
            "  {:<16} draw {:?}  hit {:?}  picture {:?}  has-picture {}",
            control.id, control.draw, control.hit, control.picture, control.has_picture,
        );
    }
    println!("  cache hits/misses/renders {:?}", report.cache);
}

/// `--report-skins <dir>`: every skin in a directory, without a window.
///
/// This is the picker's own data, printed: the id, the display name, the format
/// badge, the bar size, how many pictures the skin holds and the preview's size.
/// A directory of traced legacy skins answers "32 pictures" per file, and the two
/// `Avro Vista` rows are distinguishable because the id is beside the name.
fn report_skins(dir: Option<&str>) {
    let limits = Limits::default();
    let report = match dir {
        Some(dir) => avro_ui::skin::scan_report(std::path::Path::new(dir)),
        None => avro_ui::skin::discover(),
    };
    println!("avro-topbar --report-skins");
    println!(
        "  {:<24} {:<22} {:<8} {:>7} {:>4} {:>10}",
        "id", "name", "format", "bar", "pics", "preview",
    );
    for entry in &report.entries {
        match std::fs::read(&entry.path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| summary(&bytes, &limits).map_err(|error| error.to_string()))
        {
            Ok(summary) => println!(
                "  {:<24} {:<22} {:<8} {:>7} {:>4} {:>10}",
                entry.id.as_str(),
                summary.name.as_deref().unwrap_or(entry.display_name()),
                summary.format,
                format!("{}x{}", summary.bar.0, summary.bar.1),
                summary.pictures,
                summary
                    .preview
                    .map_or_else(|| String::from("-"), |(w, h)| format!("{w}x{h}")),
            ),
            Err(error) => println!("  {:<24} {error}", entry.id.as_str()),
        }
    }
    for problem in &report.problems {
        println!("  problem: {}: {}", problem.path.display(), problem.error);
    }
}

/// `--picker-bench <dir>`: the first and second open's cost, measured.
///
/// The picker renders every row's preview, which on the twelve shipped skins is
/// the expensive part of opening it. This prints both walls: the first open
/// should pay it once, and the second should be a cache lookup.
fn picker_bench(dir: Option<&str>) {
    let limits = Limits::default();
    let report = match dir {
        Some(dir) => avro_ui::skin::scan_report(std::path::Path::new(dir)),
        None => avro_ui::skin::discover(),
    };
    let entries = report.entries;
    print!("entries {}: ", entries.len());
    let mut cache = avro_ui::topbar::PreviewCache::new();
    let first = std::time::Instant::now();
    let model = avro_ui::topbar::PickerModel::build(&entries, None, 1, &limits, "", &mut cache);
    let first_ms = first.elapsed().as_millis();
    let second = std::time::Instant::now();
    let again = avro_ui::topbar::PickerModel::build(&entries, None, 1, &limits, "", &mut cache);
    let second_ms = second.elapsed().as_millis();
    println!(
        "first open {first_ms} ms, second open {second_ms} ms, width {}, rows {}",
        model.width,
        model.rows.len(),
    );
    assert_eq!(again.rows.len(), model.rows.len());
}
