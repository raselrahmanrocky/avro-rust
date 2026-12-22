//! Compiles the windows' `.slint` files (`docs/DECISIONS.md` R-D46).
//!
//! The gate is a `CARGO_FEATURE_*` variable, not a `cfg`: Cargo compiles a
//! build script without the package's own features, so the environment variable
//! it sets is the only way a build script can know whether an optional target
//! is being built. With both features off this script does nothing at all,
//! which is what keeps a text-service build free of the Slint compiler.

fn main() {
    println!("cargo:rerun-if-changed=ui/topbar.slint");
    println!("cargo:rerun-if-changed=ui/settings.slint");
    println!("cargo:rerun-if-changed=ui/splash.slint");
    // The bar's artwork is embedded at compile time, so a changed image has to
    // rebuild the window; the compiler does not track the files it reads. The
    // bar draws SVG artwork (R-D46).
    println!("cargo:rerun-if-changed=ui/images");

    if std::env::var_os("CARGO_FEATURE_TOPBAR").is_some() {
        let config = slint_build::CompilerConfiguration::new()
            // The bar is the original's own artwork, so the style is the desktop
            // one and only the menus use it.
            .with_style("fluent".into());
        slint_build::compile_with_config("ui/topbar.slint", config)
            .expect("the Top Bar's .slint files compile");

        // The splash window is its own component; writing it to a file of its
        // own keeps it independent of the Top Bar's generated module.
        let splash_config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
        let manifest = std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"),
        );
        let out =
            std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"))
                .join("splash.rs");
        let dependencies = slint_build::compile_with_output_path(
            manifest.join("ui/splash.slint"),
            &out,
            splash_config,
        )
        .expect("the splash .slint file compiles");
        for dependency in dependencies {
            println!("cargo:rerun-if-changed={}", dependency.display());
        }
    }

    if std::env::var_os("CARGO_FEATURE_SETTINGS").is_some() {
        // Deliberately not `compile_with_config`: that hands the generated file
        // to `include_modules!()` through `SLINT_INCLUDE_GENERATED`, and a build
        // script can only point that variable at one file. `src/settings.rs`
        // includes this output by path instead, so the two windows compile
        // independently and enabling one leaves the other alone.
        let config = slint_build::CompilerConfiguration::new().with_style("native".into());
        let manifest = std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"),
        );
        let out =
            std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"))
                .join("settings.rs");
        let dependencies =
            slint_build::compile_with_output_path(manifest.join("ui/settings.slint"), &out, config)
                .expect("the Settings dialog's .slint files compile");
        for dependency in dependencies {
            println!("cargo:rerun-if-changed={}", dependency.display());
        }
    }
}
