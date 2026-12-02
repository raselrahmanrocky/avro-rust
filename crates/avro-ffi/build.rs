//! Builds the C smoke test that a shell would compile against this library.
//!
//! The test only exists where a working C toolchain does: `cc` uses MSVC on
//! Windows and a system `cc` elsewhere. Where it cannot build `c/tests/smoke.c`
//! the crate still builds and the test is skipped, so an owner-only machine (no
//! C runtime here) and a CI runner agree on the Rust gate, and CI is what proves
//! the C view.
//!
//! The object is archived into OUT_DIR as `avro_smoke`, and the *library*
//! target gets `cargo::rustc-link-lib=static=avro_smoke`: that is the archive a
//! build script may hand to its own crate. The test does not link it; it calls
//! `avro_smoke_main` through a thin Rust shim, so the C view of the ABI is
//! exercised without asking a test binary to resolve C symbols against the
//! library's exports.

fn main() {
    println!("cargo::rerun-if-changed=c/tests/smoke.c");
    println!("cargo::rerun-if-changed=src/lib.rs");
    println!("cargo::rerun-if-changed=c/avro.h");
    println!("cargo::rustc-check-cfg=cfg(has_c_toolchain)");

    let mut build = cc::Build::new();
    build.file("c/tests/smoke.c").include("c").warnings(true);
    build.flag_if_supported("-std=c99");
    // MSVC reads source files in the host code page, so pin UTF-8.
    build.flag_if_supported("/utf-8");
    build.flag_if_supported("/D_CRT_SECURE_NO_WARNINGS");
    match build.try_compile("avro_smoke") {
        Ok(()) => println!("cargo::rustc-cfg=has_c_toolchain"),
        Err(error) => {
            println!(
                "cargo::warning=no working C toolchain: the C smoke test is skipped ({})",
                error
            );
        }
    }
}
