//! C ABI surface (plan Appendix A).
//!
//! Phase 0 exports only the version probe. The rules that bind every entry
//! point added later:
//!
//! * `extern "C"` and wrapped in `catch_unwind` — a panic must never unwind
//!   into a host application.
//! * No Rust type in a signature: no `String`, no `Vec`, no trait object.
//! * The caller owns every buffer; this library never frees caller memory.
//! * The ABI version is checked at load; a mismatch means the library refuses
//!   to activate rather than guessing.

/// The engine the ABI creates and owns.
///
/// Re-exported so the crate states its dependency on `avro-core` from Phase 0;
/// `avro_engine_new` will hand out this type by pointer once the ABI lands.
pub use avro_core::{Engine, StubEngine};

/// Version of the C ABI described in plan Appendix A.
pub const ABI_VERSION: u32 = 1;

/// Returns [`ABI_VERSION`] so a shell can refuse a mismatched library at load.
#[unsafe(no_mangle)]
pub extern "C" fn avro_abi_version() -> u32 {
    ABI_VERSION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_abi_probe_reports_the_contract_version() {
        assert_eq!(avro_abi_version(), ABI_VERSION);
    }
}
