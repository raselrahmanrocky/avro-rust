//! What a C compiler makes of `c/avro.h`, linked against the real library.
//!
//! `build.rs` compiles `c/tests/smoke.c` with `cc` and links the object into
//! the library through `avro_ffi::c_smoke`, a `#[cfg(test)]` shim that calls the C
//! `avro_smoke_main`. So this test runs the C program against the *exported*
//! `extern "C"` entry points, with the header's own view of every struct:
//! nothing in Rust would notice if `avro.h` declared a field in the wrong
//! order, and this does.
//!
//! Where no working C toolchain is installed the test says so and passes; CI
//! (Linux, macOS and Windows) is where it really runs.

#![cfg(feature = "c-smoke")]

#[test]
fn the_header_describes_the_library() {
    if !avro_ffi::c_smoke::available() {
        eprintln!("no working C toolchain: the C smoke test was not compiled");
        return;
    }
    let layout = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/national-jatiya.layout.json");
    // SAFETY: the path is UTF-8 and NUL-free; the shim only reads it, and the
    // C side only opens the file.
    let status = unsafe { avro_ffi::c_smoke::run(layout.to_str().expect("a UTF-8 path")) };
    assert_eq!(status, 0, "the C smoke test reported a failure above");
}
