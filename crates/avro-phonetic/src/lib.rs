//! Phonetic transliteration grammar (plan §2.2, work packages 1.5 and 1.6).
//!
//! The grammar, the parser and the output shaping are [`rupantor`]'s
//! (OpenBangla, MPL-2.0): it already implements Avro Phonetic's rule table, so
//! none of it is re-written here. Avro's *stateful* behaviours are not part of
//! this crate — they live in `avro-core`, because they change edit streams
//! rather than strings (plan §2.2).
//!
//! [`rupantor`]: https://github.com/OpenBangla/rupantor-rs

#![forbid(unsafe_code)]

use std::sync::OnceLock;

use rupantor::avro::AvroPhonetic;

/// The grammar is parsed once per process rather than once per call.
fn engine() -> &'static AvroPhonetic {
    static ENGINE: OnceLock<AvroPhonetic> = OnceLock::new();
    ENGINE.get_or_init(AvroPhonetic::new)
}

/// Translates a logical phonetic key sequence into Bengali text.
///
/// ```
/// assert_eq!(avro_phonetic::translate("rasT"), "রাস্ট");
/// ```
#[must_use]
pub fn translate(input: &str) -> String {
    if !input.is_ascii() {
        // `rupantor` 0.3 slices its input by byte (`stringplus-0.1.0`) and
        // panics on anything multi-byte, so non-ASCII text — an already-Bengali
        // word, a paste, a mixed line — passes through unchanged instead of
        // aborting the host. The phonetic path only ever sees ASCII keys.
        return input.to_owned();
    }
    engine().convert(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phonetic_spelling_becomes_bengali() {
        assert_eq!(translate("kotha"), "কথা");
    }

    #[test]
    fn a_phrase_is_transliterated_across_spaces() {
        // The ya-phala is compared as the precomposed U+09DF `rupantor` emits,
        // written escaped so the assertion does not depend on how this file was
        // typed.
        assert_eq!(translate("ami banglay gan gai"), "আমি বাংলা\u{09DF} গান গাই");
    }

    #[test]
    fn text_that_is_already_bengali_passes_through() {
        // Not a nicety: `rupantor` 0.3 panics on multi-byte input, so this is
        // the guard that keeps a paste from aborting the host.
        assert_eq!(translate("বাংলা"), "বাংলা");
        assert_eq!(translate("ami বাংলা"), "ami বাংলা");
    }
}
