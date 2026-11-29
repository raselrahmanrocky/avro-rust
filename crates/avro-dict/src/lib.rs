//! Trie/FST dictionary, suggestion and autocorrect (plan §5.4).
//!
//! Phase 0 stub: the dictionary is empty, no file is read, and the key path
//! does not touch it. The rule that binds every later work package here: no
//! file I/O on the key path — the default dictionary is memory-mapped from
//! `include_bytes!` and the user dictionary is loaded once at activation.

#![forbid(unsafe_code)]

use std::fmt;

/// One suggestion for a prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// The suggested word.
    pub word: String,
    /// Higher is a better match.
    pub score: u32,
}

/// Why a dictionary could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DictError {
    /// The loader is not ported yet (Phase 0).
    NotPorted,
}

impl fmt::Display for DictError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPorted => f.write_str("dictionary loading is not ported yet (Phase 0)"),
        }
    }
}

impl std::error::Error for DictError {}

/// A loaded dictionary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dict {
    entries: usize,
}

impl Dict {
    /// An empty dictionary.
    #[must_use]
    pub const fn empty() -> Self {
        Self { entries: 0 }
    }

    /// How many words the dictionary holds.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.entries
    }

    /// Whether the dictionary holds no word at all.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entries == 0
    }

    /// Suggestions for a prefix, best first.
    #[must_use]
    pub fn suggest(&self, _prefix: &str) -> Vec<Suggestion> {
        Vec::new()
    }
}

/// Loads a dictionary from its memory-mapped blob.
pub fn load(_blob: &[u8]) -> Result<Dict, DictError> {
    Err(DictError::NotPorted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phase_zero_dictionary_is_empty() {
        let dict = Dict::empty();
        assert!(dict.is_empty());
        assert_eq!(dict.len(), 0);
        assert!(dict.suggest("কথ").is_empty());
    }

    #[test]
    fn loading_is_not_ported_yet() {
        assert_eq!(load(b""), Err(DictError::NotPorted));
    }
}
