//! Linux Fcitx5 addon shell (plan §8.3) — Phase 4.
//!
//! Nothing is implemented yet. Fcitx5 addons are C++ shared libraries, so the
//! addon stays a thin C++ shim over `avro-ffi`; the Fcitx5 C++ API is not bound
//! to Rust (its ABI is unstable).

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
