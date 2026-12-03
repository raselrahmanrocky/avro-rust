//! Phonetic transliteration grammar (plan §2.2, work packages 1.5 and 1.6).
//!
//! The ordinary grammar, the parser and the output shaping are [`rupantor`]'s
//! (OpenBangla, MPL-2.0): it already implements Avro Phonetic's rule table.
//! This crate adds a narrow overlay for Borno's special punctuation sequences;
//! the rest of the rule table is not re-written here. Avro's *stateful*
//! behaviours are not part of this crate — they live in `avro-core`, because
//! they change edit streams rather than strings (plan §2.2).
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
    if !input
        .chars()
        .all(|ch| ch.is_ascii() || matches!(ch, '\u{200C}' | '\u{200D}'))
    {
        // `rupantor` 0.3 slices its input by byte (`stringplus-0.1.0`) and
        // panics on anything multi-byte, so non-ASCII text — an already-Bengali
        // word, a paste, a mixed line — passes through unchanged instead of
        // aborting the host. The phonetic path only ever sees ASCII keys.
        return input.to_owned();
    }

    let mut output = translate_special_sequences(input);
    apply_canonical_ya_rules(input, &mut output);
    output
}

/// Applies Borno's three hasanta punctuation tokens around the ordinary Avro
/// grammar.
///
/// The upstream grammar knows only `,,`, and renders it as hasanta followed by
/// ZWNJ. Borno instead has three distinct tokens: `,,` is plain hasanta,
/// while `,.` and `,..` add ZWNJ and ZWJ respectively. A following consonant
/// remains in the same parse stream, so `k,,k` is the conjunct `ক্ক`.
///
/// Colon runs are handled here too. Each colon is a visarga, except that the
/// colon immediately before a backtick becomes an ASCII colon. One optional
/// invisible joiner between the run and the backtick is accepted and ignored.
fn translate_special_sequences(input: &str) -> String {
    const HASANTA: &str = "\u{09CD}";
    const ZWNJ: &str = "\u{200C}";
    const ZWJ: &str = "\u{200D}";
    const VISARGA: &str = "\u{0983}";

    let bytes = input.as_bytes();
    let mut output = String::with_capacity(input.len() * 3);
    let mut ordinary = String::new();
    let mut after_hasanta = false;
    let mut index = 0;

    while index < bytes.len() {
        if bytes[index] == b',' {
            let special = if bytes[index..].starts_with(b",..") {
                Some((3, HASANTA, ZWJ))
            } else if bytes[index..].starts_with(b",.") {
                Some((2, HASANTA, ZWNJ))
            } else if bytes[index..].starts_with(b",,") {
                Some((2, HASANTA, ""))
            } else {
                None
            };

            if let Some((length, hasanta, joiner)) = special {
                flush_ordinary(&mut output, &mut ordinary, after_hasanta);
                output.push_str(hasanta);
                output.push_str(joiner);
                after_hasanta = true;
                index += length;
                continue;
            }
        }

        if bytes[index] == b':' {
            let run_end = bytes[index..]
                .iter()
                .position(|byte| *byte != b':')
                .map_or(bytes.len(), |offset| index + offset);
            let count = run_end - index;

            let mut backtick = run_end;
            let joiner_length = if input[backtick..].starts_with('\u{200C}')
                || input[backtick..].starts_with('\u{200D}')
            {
                3
            } else {
                0
            };
            if joiner_length != 0 {
                backtick += joiner_length;
            }

            flush_ordinary(&mut output, &mut ordinary, after_hasanta);
            after_hasanta = false;
            if bytes.get(backtick) == Some(&b'`') {
                for _ in 1..count {
                    output.push_str(VISARGA);
                }
                output.push(':');
                index = backtick + 1;
            } else {
                for _ in 0..count {
                    output.push_str(VISARGA);
                }
                index = run_end;
            }
            continue;
        }

        // Copy one complete UTF-8 scalar. The only non-ASCII characters that
        // reach this function are the optional invisible joiners handled
        // above; they are preserved if they occur elsewhere.
        let width = utf8_width(bytes[index]);
        ordinary.push_str(&input[index..index + width]);
        index += width;
    }

    flush_ordinary(&mut output, &mut ordinary, after_hasanta);
    output
}

/// Converts one ordinary key segment with the unchanged Avro grammar.
///
/// Borno treats a consonant after `,,`, `,.` or `,..` as continuing the
/// current consonant stream. An independent vowel would therefore become a
/// dependent vowel sign in Borno, while the unchanged Avro grammar renders it
/// as an independent vowel. Only that leading-vowel difference is adjusted;
/// the rest of the segment keeps the ordinary Avro rules.
fn flush_ordinary(output: &mut String, ordinary: &mut String, after_hasanta: bool) {
    if ordinary.is_empty() {
        return;
    }
    if ordinary.is_ascii() {
        if after_hasanta {
            if let Some((vowel, rest)) = leading_dependent_vowel(ordinary) {
                if vowel != 0 {
                    let sign = char::from_u32(vowel)
                        .expect("a Borno vowel sign is a Unicode scalar value");
                    output.push(sign);
                }
                if !rest.is_empty() {
                    output.push_str(&engine().convert(rest));
                }
                ordinary.clear();
                return;
            }
        }
        output.push_str(&engine().convert(ordinary));
    } else {
        output.push_str(ordinary);
    }
    ordinary.clear();
}

/// The leading vowel sign Borno uses after a consonant, plus the remaining
/// ordinary key segment.
fn leading_dependent_vowel(ordinary: &str) -> Option<(u32, &str)> {
    // Store Unicode scalar values rather than character literals. The signs
    // are Bengali combining marks, and editors can normalize a pasted mark
    // into more than one Unicode scalar. A `u32` keeps each table entry
    // unambiguous and lets the compiler check the conversion to `char`.
    const SIGNS: [(&str, u32); 12] = [
        ("OI", 0x09C8),
        ("OU", 0x09CC),
        ("a", 0x09BE),
        ("A", 0x09BE),
        ("i", 0x09BF),
        ("I", 0x09C0),
        ("u", 0x09C1),
        ("U", 0x09C2),
        ("e", 0x09C7),
        ("E", 0x09C7),
        ("o", 0),
        ("O", 0x09CB),
    ];

    SIGNS
        .iter()
        .find_map(|(key, sign)| ordinary.strip_prefix(key).map(|rest| (*sign, rest)))
}

/// The number of bytes in the UTF-8 scalar beginning with `first`.
///
/// ASCII is one byte. The only permitted non-ASCII scalars are U+200C and
/// U+200D, both of which occupy three bytes.
fn utf8_width(first: u8) -> usize {
    if first.is_ascii() { 1 } else { 3 }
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
    fn the_borno_hasanta_sequences_have_exact_unicode_output() {
        assert_eq!(translate(","), ",");
        assert_eq!(translate(",,"), "\u{09CD}");
        assert_eq!(translate(",."), "\u{09CD}\u{200C}");
        assert_eq!(translate(",.."), "\u{09CD}\u{200D}");
        assert_eq!(translate("k,,k"), "\u{0995}\u{09CD}\u{0995}");
        assert_eq!(translate("k,.k"), "\u{0995}\u{09CD}\u{200C}\u{0995}");
        assert_eq!(translate("k,..k"), "\u{0995}\u{09CD}\u{200D}\u{0995}");
        assert_eq!(translate("k,,a"), "\u{0995}\u{09CD}\u{09BE}");
        assert_eq!(translate("k,.a"), "\u{0995}\u{09CD}\u{200C}\u{09BE}");
        assert_eq!(translate("k,..a"), "\u{0995}\u{09CD}\u{200D}\u{09BE}");
        assert_eq!(translate("k,,OI"), "\u{0995}\u{09CD}\u{09C8}");
        assert_eq!(translate("k,,OU"), "\u{0995}\u{09CD}\u{09CC}");
    }

    #[test]
    fn the_colon_sequences_have_exact_unicode_output() {
        assert_eq!(translate(":"), "\u{0983}");
        assert_eq!(translate("::"), "\u{0983}\u{0983}");
        assert_eq!(translate(":::"), "\u{0983}\u{0983}\u{0983}");
        assert_eq!(translate("::::"), "\u{0983}\u{0983}\u{0983}\u{0983}");
        assert_eq!(translate(":`"), ":");
        assert_eq!(translate("::`"), "\u{0983}:");
        assert_eq!(translate(":::`"), "\u{0983}\u{0983}:");
        assert_eq!(translate(":::\u{200D}`"), "\u{0983}\u{0983}:");
    }

    #[test]
    fn text_that_is_already_bengali_passes_through() {
        // Not a nicety: `rupantor` 0.3 panics on multi-byte input, so this is
        // the guard that keeps a paste from aborting the host.
        assert_eq!(translate("বাংলা"), "বাংলা");
        assert_eq!(translate("ami বাংলা"), "ami বাংলা");
    }
}
