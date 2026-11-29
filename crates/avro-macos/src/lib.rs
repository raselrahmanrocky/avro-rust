//! macOS InputMethodKit shell and UniFFI surface (plan §8.1) — Phase 4.
//!
//! Nothing is implemented yet. The planned shape is a Swift `IMKInputController`
//! shell over a Rust static library exposed through UniFFI, which generates the
//! Swift bindings and the C header.

/// The plan phase that implements this shell.
pub const PHASE: u8 = 4;

/// The platform this shell is built for.
pub const PLATFORM: &str = "macos";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_names_its_phase_and_platform() {
        assert_eq!(PHASE, 4);
        assert_eq!(PLATFORM, "macos");
    }
}
