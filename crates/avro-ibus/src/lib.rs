//! Linux IBus engine shell (plan §8.2) — Phase 4.
//!
//! Nothing is implemented yet. The recommended shape is a thin C shim
//! implementing `IBusEngine` over the C ABI of `avro-ffi`, rather than binding
//! GObject from Rust; that decision is made in Phase 4, with the component XML
//! next to this crate.

/// The plan phase that implements this shell.
pub const PHASE: u8 = 4;

/// The platform this shell is built for.
pub const PLATFORM: &str = "linux";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_names_its_phase_and_platform() {
        assert_eq!(PHASE, 4);
        assert_eq!(PLATFORM, "linux");
    }
}
