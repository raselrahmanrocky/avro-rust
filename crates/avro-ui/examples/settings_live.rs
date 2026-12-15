//! Opens the "Customize Avro Keyboard" dialog in a real window.
//!
//! ```text
//! cargo run -p avro-ui --features settings --example settings_live
//! cargo run -p avro-ui --features settings --example settings_live -- --settings scratch.json --tab 4
//! ```
//!
//! `examples/settings_shot.rs` renders the dialog with no display, which is how
//! its geometry is checked against the reference screenshot. This example is the
//! other half: the same window with a real platform behind it, so a person can
//! click the pages, switch the options and see what `Apply` writes.
//!
//! Every action the shell would answer is printed instead, because this binary
//! is a preview and not a shell: `Help` and the state of the settings file are
//! lines on stderr, and the window stays up until it is closed.
//!
//! The options are the user's own: the window opens on what the last run of a
//! real shell saved, under `%APPDATA%\Avro\settings.json` (R-D49). `--settings`
//! points it at another file, so a preview can be thrown away afterwards.

use std::path::PathBuf;

use avro_ui::settings::{self, SettingsWindow};
use slint::ComponentHandle as _;

/// What the command line asked for.
struct Options {
    /// The settings file to read and write.
    settings: Option<PathBuf>,
    /// The page to open on, in the sidebar's order.
    tab: Option<i32>,
}

/// The number of pages `ui/settings.slint` draws.
const PAGES: i32 = 7;

/// The command line's grammar, printed when it is not understood.
const USAGE: &str = "usage: settings_live [--settings <file>] [--tab <0..6>]";

impl Options {
    /// Reads the two optional flags out of the argument list.
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self {
            settings: None,
            tab: None,
        };
        while let Some(flag) = args.next() {
            let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
            match flag.as_str() {
                "--settings" => options.settings = Some(PathBuf::from(value)),
                "--tab" => options.tab = Some(parse_tab(&value)?),
                unknown => return Err(format!("unknown flag {unknown}")),
            }
        }
        Ok(options)
    }
}

/// Reads `--tab`, the page to open on.
fn parse_tab(value: &str) -> Result<i32, String> {
    let last = PAGES - 1;
    let tab: i32 = value
        .parse()
        .map_err(|_| format!("--tab needs a page from 0 to {last}, not {value}"))?;
    if (0..PAGES).contains(&tab) {
        Ok(tab)
    } else {
        Err(format!("--tab needs a page from 0 to {last}, not {tab}"))
    }
}

/// Opens the window and returns when it closes.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = match Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(problem) => return Err(format!("{problem}\n\n{USAGE}").into()),
    };

    let window = SettingsWindow::new()?;
    // A real window is inside the system's frame, so the dialog must not draw a
    // second one (R-D48).
    window.set_native_chrome(true);
    // The path is decided here, not inside the window, so a preview can use a
    // file of its own and leave the real profile alone.
    let path = options
        .settings
        .or_else(avro_ui::settings_file::settings_path);
    if let Some(path) = &path {
        settings::load(&window, path);
        settings::bind_settings_file(&window, path.clone());
        println!("settings file: {}", path.display());
    } else {
        println!("no APPDATA: the options will not be saved");
    }
    if let Some(tab) = options.tab {
        window.set_active_tab(tab);
        println!("page: {tab}");
    }

    window.on_open_help(|| println!("Help"));
    window.show()?;
    window.run()?;
    println!("dialog closed");
    Ok(())
}
