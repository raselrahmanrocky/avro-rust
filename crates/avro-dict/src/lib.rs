//! Dictionary and word suggestion (plan §5.4).
//!
//! The FST word list and the Avro-phonetic pattern matching come from
//! [`upodesh`] (OpenBangla, MIT). Its data is compiled into the crate
//! (`include_bytes!`), so the key path does no file I/O; this crate only parses
//! the pattern tables once behind a [`OnceLock`] and sorts what comes back.
//!
//! Emoji lookups are [`emojicon`]'s (OpenBangla, MIT), the same crate `riti`
//! uses: an emoticon, a GitHub shortcode or a Bengali emoji name in, the
//! matching characters out. Its tables are compiled in too, so the lookups
//! stay on the key path without I/O.
//!
//! Not here yet: the user dictionary (loaded once at activation, per the plan's
//! no-I/O-on-the-key-path rule), autocorrect, and any ranking — [`upodesh`]
//! returns an unordered match set, so sorting is the only ordering this crate
//! can honestly give.
//!
//! [`upodesh`]: https://github.com/OpenBangla/upodesh

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::OnceLock;

use emojicon::{BengaliEmoji, Emojicon};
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

/// The roman endings that take a Bengali suffix, longest first, with the
/// base of `word` still attached to each.
///
/// The table is `riti`'s (`data/suffix.json`, MPL-2.0): `gulo` → `গুলো`,
/// `er` → `ের` and 735 more. Joining the two halves is the caller's job,
/// because the join depends on the last Bengali character of the base.
///
/// ```
/// let endings = avro_dict::split_suffixes("kothagulo");
/// assert_eq!(endings[0].1, "গুলো");
/// assert_eq!(endings[0].0, "kotha");
/// ```
#[must_use]
pub fn split_suffixes(word: &str) -> Vec<(&str, &'static str)> {
    let mut found: Vec<(&str, &'static str)> = Vec::new();
    for (roman, bengali) in suffixes().iter() {
        if let Some(base) = word.strip_suffix(roman.as_str())
            && base.chars().count() > 1
        {
            found.push((base, bengali.as_str()));
        }
    }
    // The longest ending is the most specific one: `kothagulo` is not
    // `kothagul` + `o` if the table knows `gulo`.
    found.sort_by_key(|(base, _)| std::cmp::Reverse(word.len() - base.len()));
    found.truncate(4);
    found
}

/// The suffix table, parsed once per process.
fn suffixes() -> &'static BTreeMap<String, String> {
    static SUFFIXES: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    SUFFIXES.get_or_init(|| {
        serde_json::from_str(include_str!("../data/suffix.json"))
            .expect("the suffix table is valid JSON")
    })
}

/// The emoji a typed emoticon stands for (`:-)`), as `riti` suggests it.
///
/// The table is [`emojicon`]'s, the crate OpenBangla Keyboard and Bongo both
/// use, so the same emoticon gives the same character everywhere.
///
/// ```
/// assert_eq!(avro_dict::emoji_for_emoticon(":)"), Some("😃"));
/// assert_eq!(avro_dict::emoji_for_emoticon("smile"), None);
/// ```
#[must_use]
pub fn emoji_for_emoticon(term: &str) -> Option<&'static str> {
    emojicon().get_by_emoticon(term)
}

/// The emoji a GitHub shortcode stands for (`smile` → `😀`), best first.
///
/// `riti` asks this for the roman word the user typed; the order is the
/// table's, which puts the most common reading first.
#[must_use]
pub fn emoji_by_name(name: &str) -> Vec<&'static str> {
    emojicon()
        .get_by_name(name)
        .map(Iterator::collect)
        .unwrap_or_default()
}

/// The emoji a Bengali emoji name stands for (`হাসি` → `☺`), best first.
///
/// `riti` asks this for every dictionary word it already offered, which is
/// how a transliteration picks up the icon for the word it spells.
#[must_use]
pub fn emoji_by_bengali(name: &str) -> Vec<&'static str> {
    bengali_emoji()
        .get(name)
        .map(Iterator::collect)
        .unwrap_or_default()
}

/// The emoji tables, built once per process like the word list.
fn emojicon() -> &'static Emojicon {
    static EMOJICON: OnceLock<Emojicon> = OnceLock::new();
    EMOJICON.get_or_init(Emojicon::new)
}

fn bengali_emoji() -> &'static BengaliEmoji {
    static BENGALI: OnceLock<BengaliEmoji> = OnceLock::new();
    BENGALI.get_or_init(BengaliEmoji::new)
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

    #[test]
    fn a_roman_ending_splits_into_a_base_and_a_suffix() {
        let endings = split_suffixes("kothagulo");
        assert_eq!(endings[0], ("kotha", "গুলো"));
        assert!(split_suffixes("o").is_empty(), "one letter is no base");
        assert!(
            split_suffixes("kotha")
                .iter()
                .all(|(base, _)| !base.is_empty())
        );
    }

    #[test]
    fn an_emoticon_has_its_emoji_and_a_name_has_several() {
        assert_eq!(emoji_for_emoticon(":)"), Some("😃"));
        assert_eq!(
            emoji_for_emoticon("smile"),
            None,
            "that is a name, not a face"
        );
        assert_eq!(emoji_by_name("smile"), ["😀", "😄"]);
    }

    #[test]
    fn a_bengali_emoji_name_finds_the_same_characters() {
        // The first one carries the variation selector; the table decides.
        assert_eq!(
            emoji_by_bengali("হাসি"),
            ["☺\u{fe0f}", "😀", "😁", "😃", "😄", "🙂"]
        );
        assert!(emoji_by_bengali("নেই").is_empty());
    }
}
