//! Windows TSF text service shell (plan §6) — Phase 2.
//!
//! Two pure layers exist: `key` normalises a Win32 key observation into an
//! `avro_core::KeyEvent`, and `plan` turns an `avro_core::Edit` into the
//! range operations TSF must perform. Both are free of COM and `unsafe`, so
//! they are tested on every target.
//!
//! On Windows the `profile_filter` module strictly identifies and activates
//! Avro's registered TSF profiles or the native US keyboard, and the `windows`
//! module adds the COM server: the class factory and DLL exports, the
//! `ITfTextInputProcessorEx` text service, the key and thread sinks, and the
//! `ITfEditSession` that applies a plan to a document range. All platform code
//! and all `unsafe` blocks live in those two modules.

pub mod fixed_tsf;
pub mod key;
pub mod plan;
#[cfg(windows)]
pub mod profile_filter;
pub mod store;

#[cfg(windows)]
mod windows;

/// The C ABI version this shell speaks; it refuses to activate on a mismatch.
pub use avro_ffi::ABI_VERSION;

/// The plan phase that implements this shell.
pub const PHASE: u8 = 2;

/// The platform this shell is built for.
pub const PLATFORM: &str = "windows";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_names_its_phase_and_platform() {
        assert_eq!(PHASE, 2);
        assert_eq!(PLATFORM, "windows");
    }
}
