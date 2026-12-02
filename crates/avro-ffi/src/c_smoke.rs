//! The shim that runs the C smoke test (`c/tests/smoke.c`) against this
//! library.
//!
//! The module is behind the `c-smoke` feature; `build.rs` links the object in
//! only when a working C toolchain is present, so the declaration sits behind
//! `has_c_toolchain` as well.

/// Whether `build.rs` compiled the C smoke test.
pub const fn available() -> bool {
    cfg!(has_c_toolchain)
}

#[cfg(has_c_toolchain)]
unsafe extern "C" {
    /// The entry point of `c/tests/smoke.c`; it returns `0` when every check
    /// passed.
    fn avro_smoke_main(
        argc: core::ffi::c_int,
        argv: *mut *mut core::ffi::c_char,
    ) -> core::ffi::c_int;
}

/// Runs the C smoke test on `layout_path`, returning its exit status.
///
/// # Safety
///
/// `layout_path` must be NUL-free and valid for the call; the C side only
/// reads it and opens the file it names.
#[cfg(has_c_toolchain)]
pub unsafe fn run(layout_path: &str) -> core::ffi::c_int {
    let layout = std::ffi::CString::new(layout_path).expect("a NUL-free path");
    let mut argv: [*mut core::ffi::c_char; 3] = [
        c"avro_smoke".as_ptr().cast_mut(),
        layout.as_ptr().cast_mut(),
        core::ptr::null_mut(),
    ];
    // SAFETY: `argv` is a NULL-terminated array of valid NUL-terminated
    // strings that outlive the call, and the C side only reads them.
    unsafe { avro_smoke_main(2, argv.as_mut_ptr()) }
}

/// The stub used when no C toolchain was found: there is nothing to run, and
#[cfg(not(has_c_toolchain))]
pub const fn run(_layout_path: &str) -> core::ffi::c_int {
    0
}
