//! Runs the native `HMENU` Tools menu in a real window.
//!
//! ```text
//! cargo run -p avro-ui --features native-menu --example native_menu_demo
//! ```
//!
//! The window opens the Tools menu on a click, and the encoding rows answer a
//! right click with their own context menu while the encoding menu stays visible
//! underneath. The icon strip at the bottom blends the menu's own `hbmpItem`
//! bitmaps over a checkerboard, so a broken premultiplied-alpha conversion is
//! visible rather than only asserted in a test.
//!
//! This binary exists to check the two things a unit test cannot: that Windows
//! really delivers `WM_MENURBUTTONUP` for the encoding rows, and that
//! `TPM_RECURSE` keeps the parent menu up while the context menu is tracked.

fn main() -> std::io::Result<()> {
    #[cfg(not(windows))]
    {
        eprintln!("native menus need Windows: there is no HMENU to show here");
        return Ok(());
    }

    #[cfg(windows)]
    {
        println!("Avro native menu demo");
        println!("  click the panel, or right click, to open the Tools menu");
        println!("  hover \"Select ANSI Encoding\" and RIGHT click V1 ... V7");
        println!("  close the window (or press Esc) to exit");
        avro_ui::wnd_proc::run_demo()
    }
}
