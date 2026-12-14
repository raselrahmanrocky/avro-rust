//! Compiles the Top Bar's `.slint` files (`docs/DECISIONS.md` R-D46).
//!
//! The gate is `CARGO_FEATURE_TOPBAR`, not a `cfg`: Cargo compiles a build
//! script without the package's own features, so the environment variable it
//! sets is the only way a build script can know whether the optional target is
//! being built. With the feature off this script does nothing at all, which is
//! what keeps a text-service build free of the Slint compiler.

fn main() {
    println!("cargo:rerun-if-changed=ui/topbar.slint");
    // The bar's artwork is embedded at compile time, so a changed image has to
    // rebuild the window; the compiler does not track the files it reads. The
    // bar draws SVG artwork (R-D46).
    println!("cargo:rerun-if-changed=ui/images");

    if std::env::var_os("CARGO_FEATURE_TOPBAR").is_none() {
        return;
    }
    let config = slint_build::CompilerConfiguration::new()
        // The bar is the original's own artwork, so the style is the desktop
        // one and only the menus use it.
        .with_style("fluent".into());
    slint_build::compile_with_config("ui/topbar.slint", config)
        .expect("the Top Bar's .slint files compile");
}
