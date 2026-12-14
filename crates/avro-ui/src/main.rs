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

use avro_ui::topbar::AvroTopBarController;

fn main() -> Result<(), slint::PlatformError> {
    let controller = AvroTopBarController::new()?;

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

    controller.bind_launchers(
        || println!("Layout Viewer"),
        || println!("Avro Mouse"),
        || println!("Web"),
        || println!("Help"),
        || println!("Locate Keyboard Layout"),
    );

    controller.bind_menu_commands(|command| println!("Menu => {command}"));
    controller.bind_tray(|| println!("Jump to system tray"));

    controller.run()
}
