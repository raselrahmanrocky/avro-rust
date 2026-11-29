//! Phonetic transliteration grammar (plan §2.2, work packages 1.5 and 1.6).
//!
//! Phase 0 stub. The grammar itself is Avro's rule table; `riti` (MPL-2.0) is
//! a candidate dependency for the parser once `cargo deny` has passed on it.
//! Avro's *stateful* behaviours are not part of this crate: they live in
//! `avro-core`, because they change edit streams rather than strings (plan
//! §2.2).

#![forbid(unsafe_code)]

use std::fmt;

/// Why a phonetic translation could not be performed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhoneticError {
    /// The grammar is not ported yet (Phase 0).
    NotPorted,
}

impl fmt::Display for PhoneticError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPorted => f.write_str("phonetic grammar is not ported yet (Phase 0)"),
        }
    }
}

impl std::error::Error for PhoneticError {}

/// Translates a logical phonetic key sequence into Bengali text.
pub fn translate(_input: &str) -> Result<String, PhoneticError> {
    Err(PhoneticError::NotPorted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_is_not_ported_yet() {
        assert_eq!(translate("kotha"), Err(PhoneticError::NotPorted));
    }
}
