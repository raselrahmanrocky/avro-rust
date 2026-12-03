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

    let mut output = engine().convert(input);
    apply_canonical_ya_rules(input, &mut output);
    output
}

/// Applies the canonical word-initial `y`/`Y`/`Z` rules.
///
/// The upstream grammar renders an initial lowercase `y` as `ইয়`, while the
/// canonical Avro Phonetic layout renders it as ya-phala (`য়`). The same
/// initial sequence has two further special forms: `yy` is ya-phala followed
/// by hasanta-ya (`য়্য`), and `yZ` is hasanta-ya only (`্য`). Uppercase
/// `Y` and `YY` already have the canonical output in the upstream grammar.
///
/// The correction is deliberately limited to the beginning of a word. Inside
/// a word, lowercase `y` remains context-sensitive: it is ya-phola after a
/// vowel and hasanta-ya after a consonant.
fn apply_canonical_ya_rules(input: &str, output: &mut String) {
    // Use code points rather than Bengali string literals here. The source
    // file is UTF-8 and editors may normalize visible `য়` into the
    // equivalent `য` + nukta sequence, while the grammar emits the
    // precomposed U+09DF.
    const BENGALI_INDEPENDENT_I: &str = "\u{0987}";
    const BENGALI_YA_PHALA: &str = "\u{09DF}";

    if input.starts_with("yZ") {
        // The upstream result begins with independent `ই` plus ya-phala; the
        // canonical `yZ` form drops both and leaves hasanta-ya.
        if let Some(rest) = output
            .strip_prefix(BENGALI_INDEPENDENT_I)
            .and_then(|rest| rest.strip_prefix(BENGALI_YA_PHALA))
        {
            *output = rest.to_owned();
        }
    } else if input.starts_with('y') {
        // The upstream result begins with independent `ই`; only that sign
        // differs from the canonical initial ya-phala.
        if let Some(rest) = output.strip_prefix(BENGALI_INDEPENDENT_I) {
            *output = rest.to_owned();
        }
    }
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
    fn the_canonical_initial_ya_rules_have_exact_unicode_output() {
        assert_eq!(translate("y"), "\u{09DF}");
        assert_eq!(translate("Y"), "\u{09DF}");
        assert_eq!(translate("yy"), "\u{09DF}\u{09CD}\u{09AF}");
        assert_eq!(translate("YY"), "\u{09DF}\u{09DF}");
        assert_eq!(translate("yZ"), "\u{09CD}\u{09AF}");
    }

    #[test]
    fn text_that_is_already_bengali_passes_through() {
        // Not a nicety: `rupantor` 0.3 panics on multi-byte input, so this is
        // the guard that keeps a paste from aborting the host.
        assert_eq!(translate("বাংলা"), "বাংলা");
        assert_eq!(translate("ami বাংলা"), "ami বাংলা");
    }
}
