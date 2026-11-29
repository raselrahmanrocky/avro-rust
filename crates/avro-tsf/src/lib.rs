//! Windows TSF text service shell (plan §6) — Phase 2.
//!
//! Nothing is implemented yet. The crate exists from Phase 0 so that the
//! workspace, the dependency rules and the five-target build matrix are
//! exercised before the first shell lands. The TSF interfaces
//! (`ITfTextInputProcessorEx`, `ITfKeyEventSink`, `ITfCompositionSink`, …) and
//! the four DLL exports arrive with work packages 2.x, and this is where the
//! project's `unsafe` blocks will live — each with a `// SAFETY:` note.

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
