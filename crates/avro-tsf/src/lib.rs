//! Windows TSF text service shell (plan §6) — Phase 2.
//!
//! Two pure layers exist: [`key`] normalises a Win32 key observation into an
//! [`avro_core::KeyEvent`], and [`plan`] turns an [`avro_core::Edit`] into the
//! range operations TSF must perform. Both are free of COM and `unsafe`, so
//! they are tested on every target. The interfaces (`ITfTextInputProcessorEx`,
//! `ITfKeyEventSink`, `ITfCompositionSink`, …), the DLL exports and the
//! `unsafe` blocks arrive with the next step of WP-07, each with a
//! `// SAFETY:` note.

pub mod key;
pub mod plan;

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
