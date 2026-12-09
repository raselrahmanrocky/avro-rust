//! Build settings for the Windows text service.
//!
//! rustc exports the `#[no_mangle]` functions of a cdylib with `/EXPORT:`
//! directives and never appends `,PRIVATE`, so link.exe warns LNK4104 for the
//! four COM entry points the DLL has to export. Adding a second, private export
//! by hand duplicates the directive (LNK4197), and the export table is correct
//! either way; this is rust-lang/rust#164755. The ignore is scoped to this
//! crate's cdylib and to that one warning.
//!
//! The flag is MSVC-specific; GNU ld does not know it.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo::rustc-cdylib-link-arg=/IGNORE:4104");
    }
}
