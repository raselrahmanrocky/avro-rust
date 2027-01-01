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
//! Beside `upodesh`'s list, [`suggest`] searches a second word list compiled
//! from the Bangla dictionaries the user exported from another keyboard
//! (`data/bangla-words.tsv`): a roman key, the Bengali word and a weight. Two
//! things make it useful where `upodesh` misses. It holds words the shipped
//! list does not (`স্বাধীনতা`, everyday inflections), and its keys come from
//! that keyboard's own phonetic map as well as from [`to_phonetic`], so a
//! spelling `upodesh` does not recognise still finds its word.
//!
//! Both sides drop the `h` of `sh`, `bh`, `th` and `kh` before comparing, so
//! `shadhinota` reaches the table's `sadhinota`. The collapse makes short
//! prefixes broad, which is why weights decide the order: a word the other
//! keyboard ranked as common comes before an unranked one.
//!
//! A fixed layout types Bengali script, so [`suggest_fixed`] searches the
//! non-phonetic word list (`data/bangla-fixed-words.tsv`) by Bengali prefix
//! instead.
//!
//! Not here yet: the user dictionary (loaded once at activation, per the plan's
//! no-I/O-on-the-key-path rule) and autocorrect.
//!
//! [`upodesh`]: https://github.com/OpenBangla/upodesh

#![forbid(unsafe_code)]

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};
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

/// How many matching rows one prefix keeps before it sorts them.
///
/// The `h`-less keys are broad, so a prefix of one letter can match more than
/// twenty thousand rows. Every one of them is read, and the best by rank are
/// selected before the sort: sorting them all, with the text as the last
/// comparison, cost a millisecond on a one-letter prefix. The slack over
/// [`WORD_LIMIT`] is for rows that repeat a word, which the dedup drops.
const KEEP_LIMIT: usize = 512;

/// How many table words one call returns.
const WORD_LIMIT: usize = 128;

/// The compiled word table, kept as one static string.
const WORD_DATA: &str = include_str!("../data/bangla-words.tsv");

/// One row is packed into 64 bits: a 32-bit byte offset into [`WORD_DATA`], the
/// key's byte length, and the 16-bit weight. The key and text are slices of the
/// static table, so the parsed index stays about 2 MB instead of a `Vec` of fat
/// pointers to the same bytes.
fn pack_row(start: u32, key_len: u8, weight: u16) -> u64 {
    u64::from(start) | (u64::from(key_len) << 32) | (u64::from(weight) << 40)
}

fn row_start(row: u64) -> usize {
    (row & 0xFFFF_FFFF) as usize
}

fn row_key_len(row: u64) -> usize {
    ((row >> 32) & 0xFF) as usize
}

fn row_weight(row: u64) -> u16 {
    ((row >> 40) & 0xFFFF) as u16
}

/// The line beginning at `start`, without its line ending.
fn line_at(start: usize) -> &'static str {
    let rest = &WORD_DATA[start..];
    let end = rest.find('\n').unwrap_or(rest.len());
    let line = &rest[..end];
    line.strip_suffix('\r').unwrap_or(line)
}

/// The roman search key of a packed row: lower case and without `h`.
fn row_key(row: u64) -> &'static str {
    let line = line_at(row_start(row));
    line.get(..row_key_len(row)).unwrap_or("")
}

/// The Bengali word of a packed row.
fn row_text(row: u64) -> &'static str {
    let line = line_at(row_start(row));
    let rest = line.get(row_key_len(row) + 1..).unwrap_or("");
    let end = rest.find('\t').unwrap_or(rest.len());
    &rest[..end]
}

fn parse_row_fields(line: &str) -> Option<(u8, u16)> {
    let mut parts = line.split('\t');
    let key = parts.next()?;
    let _text = parts.next()?;
    let weight = parts.next()?.parse::<u16>().ok()?;
    let key_len = u8::try_from(key.len()).ok()?;
    Some((key_len, weight))
}

/// The compiled word index, built once per process.
fn words() -> &'static [u64] {
    static WORDS: OnceLock<Vec<u64>> = OnceLock::new();
    WORDS.get_or_init(|| {
        let mut rows = Vec::with_capacity(WORD_DATA.len() / 33 + 1);
        let mut offset = 0usize;
        for chunk in WORD_DATA.split_inclusive('\n') {
            let start = offset;
            offset += chunk.len();
            let line = chunk.strip_suffix('\n').unwrap_or(chunk);
            let line = line.strip_suffix('\r').unwrap_or(line);
            let Ok(start) = u32::try_from(start) else {
                continue;
            };
            if let Some((key_len, weight)) = parse_row_fields(line) {
                rows.push(pack_row(start, key_len, weight));
            }
        }
        rows.sort_unstable_by(|&left, &right| {
            row_key(left)
                .cmp(row_key(right))
                .then_with(|| row_weight(right).cmp(&row_weight(left)))
                .then_with(|| row_text(left).cmp(row_text(right)))
        });
        rows
    })
}

/// The form both sides of a comparison use: lower case, without `h`.
fn search_key(typed: &str) -> String {
    typed
        .to_lowercase()
        .chars()
        .filter(|ch| *ch != 'h')
        .collect()
}

/// Every dictionary word the typed phonetic prefix can match, best first.
///
/// The input is what the user typed in Avro Phonetic spelling (`shadhinota`),
/// not Bengali script; `upodesh` is what turns it into candidate words, and
/// the compiled word list adds the words it does not know.
///
/// ```
/// assert!(avro_dict::suggest("shadhinota").iter().any(|word| word == "স্বাধীনতা"));
/// ```
#[must_use]
pub fn suggest(prefix: &str) -> Vec<String> {
    // A one-letter prefix matches thousands of rows, so the duplicate check is
    // a hash set: a linear scan over the kept words made `a` cost a
    // millisecond on its own.
    let mut found: Vec<&str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();

    let key = search_key(prefix);
    if !key.is_empty() {
        let rows = words();
        let start = rows.partition_point(|&row| row_key(row) < key.as_str());
        // A row whose key is exactly what the user typed is the word they
        // asked for; a common word that only shares the prefix comes after it.
        // Without this `kotha` would list `কোথায়` first because the export
        // ranks it and leaves `কথা` unranked.
        let rank = |row: &u64| (row_key(*row) != key, Reverse(row_weight(*row)));
        let mut hits: Vec<u64> = rows[start..]
            .iter()
            .take_while(|&&row| row_key(row).starts_with(&key))
            .copied()
            .collect();
        if hits.len() > KEEP_LIMIT {
            hits.select_nth_unstable_by_key(KEEP_LIMIT, rank);
            hits.truncate(KEEP_LIMIT);
        }
        hits.sort_unstable_by_key(rank);
        for row in hits {
            if found.len() >= WORD_LIMIT {
                break;
            }
            let text = row_text(row);
            if seen.insert(text) {
                found.push(text);
            }
        }
    }

    let mut shipped = engine().suggest(prefix);
    shipped.sort();
    shipped.dedup();
    for word in &shipped {
        if seen.insert(word.as_str()) {
            found.push(word.as_str());
        }
    }

    found.into_iter().map(ToOwned::to_owned).collect()
}

/// The fixed-layout word list: Bengali words with a common-word weight.
///
/// The data is the non-phonetic dictionary the user exported from Avro
/// Keyboard (`data/bangla-fixed-words.tsv`), one `word<TAB>weight` row per
/// line, sorted by word so a prefix lookup is one binary search. The weight
/// carries the exported common-word ranking; default zero sorts last.
const FIXED_WORD_DATA: &str = include_str!("../data/bangla-fixed-words.tsv");

/// The line of a fixed-layout row without its line ending.
fn fixed_line_at(start: usize) -> &'static str {
    let rest = &FIXED_WORD_DATA[start..];
    let end = rest.find('\n').unwrap_or(rest.len());
    let line = &rest[..end];
    line.strip_suffix('\r').unwrap_or(line)
}

/// The Bengali word of a fixed-layout row.
fn fixed_row_word(row: u64) -> &'static str {
    let line = fixed_line_at(row_start(row));
    line.get(..row_key_len(row)).unwrap_or("")
}

/// The common-word weight of a fixed-layout row.
fn fixed_row_weight(row: u64) -> u16 {
    row_weight(row)
}

/// The fixed-layout word index, built once per process.
fn fixed_words() -> &'static [u64] {
    static FIXED: OnceLock<Vec<u64>> = OnceLock::new();
    FIXED.get_or_init(|| {
        let mut rows = Vec::with_capacity(FIXED_WORD_DATA.len() / 16 + 1);
        let mut offset = 0usize;
        for chunk in FIXED_WORD_DATA.split_inclusive('\n') {
            let start = offset;
            offset += chunk.len();
            let line = chunk.strip_suffix('\n').unwrap_or(chunk);
            let line = line.strip_suffix('\r').unwrap_or(line);
            let Ok(start) = u32::try_from(start) else {
                continue;
            };
            let mut parts = line.split('\t');
            let Some(word) = parts.next() else {
                continue;
            };
            let Some(weight) = parts.next().and_then(|weight| weight.parse::<u16>().ok()) else {
                continue;
            };
            let Ok(key_len) = u8::try_from(word.len()) else {
                continue;
            };
            rows.push(pack_row(start, key_len, weight));
        }
        rows.sort_unstable_by(|&left, &right| fixed_row_word(left).cmp(fixed_row_word(right)));
        rows
    })
}

/// Every fixed-layout dictionary word that starts with `prefix`, best first.
///
/// The input is Bengali text typed with a fixed layout (`আম`), not roman keys.
/// An exact word comes first, then the common-word weight, then the shorter
/// word, so typing `আম` offers `আম`, `আমার`, `আমাদের` before rare long words.
///
/// ```
/// assert!(avro_dict::suggest_fixed("আম").iter().any(|word| word == "আমার"));
/// ```
#[must_use]
pub fn suggest_fixed(prefix: &str) -> Vec<String> {
    if prefix.is_empty() {
        return Vec::new();
    }
    let rows = fixed_words();
    let start = rows.partition_point(|&row| fixed_row_word(row) < prefix);
    let rank = |row: &u64| {
        let word = fixed_row_word(*row);
        (
            word != prefix,
            Reverse(fixed_row_weight(*row)),
            word.chars().count(),
            word,
        )
    };
    let mut hits: Vec<u64> = rows[start..]
        .iter()
        .take_while(|&&row| fixed_row_word(row).starts_with(prefix))
        .copied()
        .collect();
    if hits.len() > KEEP_LIMIT {
        hits.select_nth_unstable_by_key(KEEP_LIMIT, rank);
        hits.truncate(KEEP_LIMIT);
    }
    hits.sort_unstable_by_key(rank);
    hits.into_iter()
        .take(WORD_LIMIT)
        .map(|row| fixed_row_word(row).to_owned())
        .collect()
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
        assert!(suggest("shadhinota").iter().any(|word| word == "স্বাধীনতা"));
    }

    #[test]
    fn a_bengali_prefix_finds_fixed_layout_words() {
        let words = suggest_fixed("আম");
        assert!(words.iter().any(|word| word == "আমার"), "{words:?}");
        assert!(words.iter().all(|word| word.starts_with("আম")));
        assert_eq!(words[0], "আম", "an exact word comes first");
    }

    #[test]
    fn a_fixed_prefix_ranks_common_words_before_rare_ones() {
        let words = suggest_fixed("ক");
        assert_eq!(words[0], "করতে", "{words:?}");
        assert!(suggest_fixed("").is_empty());
    }

    #[test]
    fn a_prefix_with_several_readings_returns_all_of_them() {
        let words = suggest("chup");
        assert!(words.iter().any(|word| word == "চুপ"), "{words:?}");
        assert!(words.iter().any(|word| word == "ছুপ"), "{words:?}");
    }

    #[test]
    fn the_table_adds_the_words_the_shipped_list_lacks() {
        // `স্বাধীনতা` is in the shipped list already; `আমার` and the everyday
        // inflections come from the table.
        let words = suggest("amar");
        assert!(words.iter().any(|word| word == "আমার"), "{words:?}");
        assert!(words.len() > 1, "{words:?}");
    }

    #[test]
    fn a_one_letter_prefix_reads_the_whole_key_group() {
        // `kyek` sits near the end of the `k` group, past the first four
        // thousand rows an alphabetical cut would keep.
        // The table writes the ya-phala as the precomposed U+09DF.
        let words = suggest("k");
        assert!(words.iter().any(|word| word == "ক\u{09df}েক"), "{words:?}");
    }

    #[test]
    fn the_h_of_the_aspirated_letters_does_not_matter() {
        assert_eq!(suggest("shadhinota")[0], suggest("sadhinota")[0]);
        assert!(suggest("balo").iter().any(|word| word == "ভালো"));
    }

    #[test]
    fn a_ranked_word_comes_before_an_unranked_one() {
        let words = suggest("balo");
        let first = words.iter().position(|word| word == "ভালো").expect("ভালো");
        assert!(first < words.len().min(8), "{words:?}");
    }

    #[test]
    fn no_word_repeats_in_a_list() {
        let words = suggest("bhalo");
        let mut seen = words.clone();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), words.len());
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
