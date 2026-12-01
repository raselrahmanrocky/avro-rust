//! Dictionary and word suggestion (plan §5.4).
//!
//! The FST word list and the Avro-phonetic pattern matching come from
//! [`upodesh`] (OpenBangla, MIT). Its data is compiled into the crate
//! (`include_bytes!`), so the key path does no file I/O; this crate only parses
//! the pattern tables once behind a [`OnceLock`] and sorts what comes back.
//!
//! Not here yet: the user dictionary (loaded once at activation, per the plan's
//! no-I/O-on-the-key-path rule), autocorrect, and any ranking — [`upodesh`]
//! returns an unordered match set, so sorting is the only ordering this crate
//! can honestly give.
//!
//! [`upodesh`]: https://github.com/OpenBangla/upodesh

#![forbid(unsafe_code)]

use std::sync::OnceLock;

use upodesh::avro::Suggest;

/// The embedded word list and pattern tables, built once per process.
fn engine() -> &'static Suggest {
    static ENGINE: OnceLock<Suggest> = OnceLock::new();
    ENGINE.get_or_init(Suggest::new)
}

/// Strips a Bengali word's noun inflections (`টি`, `কে`, `তে` …), so a
/// suggestion can be matched against what the user typed.
///
/// The rules are `mul`'s (OpenBangla, MIT), not re-derived here.
///
/// ```
/// assert_eq!(avro_dict::stem("বাংলা\u{09DF}"), "বাংলা");
/// ```
#[must_use]
pub fn stem(word: &str) -> String {
    mul::noun_stemmer(word)
}

/// The Avro-Phonetic spelling of a Bengali word, for romanised search.
///
/// `dhoni` (OpenBangla, MIT) produces it; its own docs note the output follows
/// Avro Phonetic's scheme rather than reproducing it exactly, so this is a
/// search key, not a round-trip with `avro-phonetic`.
///
/// ```
/// assert_eq!(avro_dict::to_phonetic("আমি"), "ami");
/// ```
#[must_use]
pub fn to_phonetic(text: &str) -> String {
    dhoni::convert_to_phonetic(text)
}

/// Every dictionary word the typed phonetic prefix can match, sorted.
///
/// The input is what the user typed in Avro Phonetic spelling (`shadhinota`),
/// not Bengali script; `upodesh` is what turns it into candidate words.
#[must_use]
pub fn suggest(prefix: &str) -> Vec<String> {
    let mut words = engine().suggest(prefix);
    words.sort();
    words.dedup();
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phonetic_prefix_finds_its_word() {
        assert_eq!(suggest("shadhinota"), ["স্বাধীনতা"]);
    }

    #[test]
    fn a_prefix_with_several_readings_returns_all_of_them() {
        assert_eq!(suggest("chup"), ["চুপ", "ছুপ"]);
    }

    #[test]
    fn an_unmatchable_prefix_finds_nothing() {
        assert!(suggest("6t``").is_empty());
    }

    #[test]
    fn noun_inflections_are_stripped() {
        // The ya-phala is written as U+09DF: `mul` matches the precomposed form
        // and leaves য + ় untouched, which is worth knowing before feeding it
        // text that came from somewhere else.
        assert_eq!(stem("বাংলা\u{09DF}"), "বাংলা");
        assert_eq!(stem("মানুষকে"), "মানুষ");
    }

    #[test]
    fn a_bengali_word_gets_a_phonetic_search_key() {
        assert_eq!(to_phonetic("আমি"), "ami");
    }
}
