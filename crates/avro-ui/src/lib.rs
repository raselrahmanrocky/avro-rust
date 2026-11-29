//! Top Bar, Layout Viewer and Converter UI (plan §7) — Phase 3.
//!
//! Nothing is implemented yet. The provisional choice is Slint for the always
//! on-top Top Bar and Tauri v2 for Settings and the Converter
//! (`docs/DECISIONS.md` R-D4); both are revisitable because no code depends on
//! them yet.

/// The plan phase that implements this crate.
pub const PHASE: u8 = 3;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ui_names_its_phase() {
        assert_eq!(PHASE, 3);
    }
}
