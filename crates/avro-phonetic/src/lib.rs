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
/// Backslash runs follow BornoTSF's split rule. A single backslash translates
/// the left side and keeps one literal backslash; a double backslash leaves
/// the left side raw and drops both. Longer runs keep half the backslashes,
/// translating the left side when the run length is even and leaving it raw
/// when the run length is odd.
///
/// ```
/// assert_eq!(avro_phonetic::translate("rasT"), "রাস্ট");
/// assert_eq!(avro_phonetic::translate("facebook\\\\-er"), "facebook-এর");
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

    translate_escaped(input)
}

/// Applies the BornoTSF escaping split at the first backslash run.
///
/// The left side is translated only for a single backslash or an even run of
/// four or more; every other run keeps the left side raw. A run of two has no
/// literal backslash at all. The right side is parsed recursively, so later
/// runs follow the same rule.
fn translate_escaped(input: &str) -> String {
    let Some(position) = input.find('\\') else {
        return translate_plain(input);
    };

    let run = input[position..]
        .bytes()
        .take_while(|byte| *byte == b'\\')
        .count();
    let left = &input[..position];
    let right = &input[position + run..];

    let (mut output, slashes) = match run {
        1 => (translate_plain(left), 1),
        2 => (left.to_owned(), 0),
        n if n % 2 == 1 => (left.to_owned(), (n - 1) / 2),
        n => (translate_plain(left), n / 2),
    };
    output.push_str(&"\\".repeat(slashes));
    output.push_str(&translate_escaped(right));
    output
}

/// Translates one segment that contains no backslash.
fn translate_plain(input: &str) -> String {
    let mut output = translate_special_sequences(input);
    apply_canonical_ya_rules(input, &mut output);
    output
}

/// Applies Borno's punctuation, symbol and diacritic tokens around the
/// ordinary Avro grammar.
///
/// The upstream grammar knows only `,,`, and renders it as hasanta followed by
/// ZWNJ. Borno instead has three distinct tokens: `,,` is plain hasanta,
/// while `,.` and `,..` add ZWNJ and ZWJ respectively. A following consonant
/// remains in the same parse stream, so `k,,k` is the conjunct `ক্ক`.
///
/// Colon runs are handled here too. Each colon is a visarga, except that the
/// colon immediately before a backtick becomes an ASCII colon. One optional
/// invisible joiner between the run and the backtick is accepted and ignored.
///
/// The Borno symbol tokens, the nukta token, the literal double backtick, the
/// double danda and the official `km` conjunct are matched longest-first. The
/// pending ordinary segment is flushed before a fixed token is emitted, so the
/// token is not fed to `rupantor`.
fn translate_special_sequences(input: &str) -> String {
    const HASANTA: &str = "\u{09CD}";
    const ZWNJ: &str = "\u{200C}";
    const ZWJ: &str = "\u{200D}";
    const VISARGA: &str = "\u{0983}";
    const KHANDA_TA: &str = "\u{09CE}";
    const CHANDRABINDU: &str = "\u{0981}";
    const NUKTA: &str = "\u{09BC}";
    const BENGALI_KA: &str = "\u{0995}";
    const DOUBLE_DANDA: &str = "\u{0965}";

    let bytes = input.as_bytes();
    let mut output = String::with_capacity(input.len() * 3);
    let mut ordinary = String::new();
    let mut after_hasanta = false;
    let mut after_km = false;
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
                flush_ordinary(&mut output, &mut ordinary, after_hasanta, after_km);
                output.push_str(hasanta);
                after_km = false;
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

            flush_ordinary(&mut output, &mut ordinary, after_hasanta, after_km);
            after_hasanta = false;
            after_km = false;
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

        // Borno symbols. The khanda-ta forms and the literal backtick pair
        // are checked in this order so `t``` is not split into `t` plus the
        // generic double-backtick token.
        if bytes[index..].starts_with(b"t``") {
            emit_token(
                &mut output,
                &mut ordinary,
                &mut after_hasanta,
                &mut after_km,
                KHANDA_TA,
            );
            index += 3;
            continue;
        }

        if bytes[index..].starts_with(b"TH") {
            emit_token(
                &mut output,
                &mut ordinary,
                &mut after_hasanta,
                &mut after_km,
                KHANDA_TA,
            );
            index += 2;
            continue;
        }

        if bytes[index] == b'X' {
            emit_token(
                &mut output,
                &mut ordinary,
                &mut after_hasanta,
                &mut after_km,
                KHANDA_TA,
            );
            index += 1;
            continue;
        }

        if bytes[index..].starts_with(b"xx") {
            emit_token(
                &mut output,
                &mut ordinary,
                &mut after_hasanta,
                &mut after_km,
                CHANDRABINDU,
            );
            index += 2;
            continue;
        }

        if bytes[index..].starts_with(b"./") {
            emit_token(
                &mut output,
                &mut ordinary,
                &mut after_hasanta,
                &mut after_km,
                NUKTA,
            );
            index += 2;
            continue;
        }

        if bytes[index] == b'.' {
            let run = bytes[index..]
                .iter()
                .take_while(|byte| **byte == b'.')
                .count();
            let after_digit = ordinary.as_bytes().last().is_some_and(u8::is_ascii_digit);
            let before_digit = bytes.get(index + run).is_some_and(u8::is_ascii_digit);
            if !after_digit && !before_digit {
                if run == 2 {
                    emit_token(
                        &mut output,
                        &mut ordinary,
                        &mut after_hasanta,
                        &mut after_km,
                        DOUBLE_DANDA,
                    );
                    index += 2;
                    continue;
                }
                if run == 3 {
                    // The ellipsis form is one ASCII full stop, not three
                    // dandas; it stays inside the same composition buffer.
                    emit_token(
                        &mut output,
                        &mut ordinary,
                        &mut after_hasanta,
                        &mut after_km,
                        ".",
                    );
                    index += 3;
                    continue;
                }
            }
        }

        // The official old engine emits a fixed `ক্ম` for `km`, but the
        // following key still participates in normal parsing. Keep the `m`
        // in the ordinary stream; its converted `ম` completes the fixed
        // `ক` + hasanta, and flush_after_km removes only an unwanted hasanta.
        //
        // A preceding k, l, n or s already consumed this k in the official
        // grammar (`kk`, `lk`, `nk`, `sk`), so leave the pair for the
        // ordinary parser instead.
        let km_consumed = ordinary
            .as_bytes()
            .last()
            .is_some_and(|byte| matches!(*byte, b'k' | b'l' | b'n' | b's'));
        if !km_consumed && bytes[index..].starts_with(b"km") {
            flush_ordinary(&mut output, &mut ordinary, after_hasanta, after_km);
            output.push_str(BENGALI_KA);
            output.push_str(HASANTA);
            after_hasanta = true;
            after_km = true;
            index += 1;
            continue;
        }

        if bytes[index..].starts_with(b"``") {
            emit_token(
                &mut output,
                &mut ordinary,
                &mut after_hasanta,
                &mut after_km,
                "`",
            );
            index += 2;
            continue;
        }

        // Copy one complete UTF-8 scalar. The only non-ASCII characters that
        // reach this function are the optional invisible joiners handled
        // above; they are preserved if they occur elsewhere.
        let width = utf8_width(bytes[index]);
        ordinary.push_str(&input[index..index + width]);
        index += width;
    }

    flush_ordinary(&mut output, &mut ordinary, after_hasanta, after_km);
    output
}

/// Converts one ordinary key segment with the unchanged Avro grammar.
///
/// Borno treats a consonant after `,,`, `,.` or `,..` as continuing the
/// current consonant stream. An independent vowel would therefore become a
/// dependent vowel sign in Borno, while the unchanged Avro grammar renders it
/// as an independent vowel. Only that leading-vowel difference is adjusted;
/// the rest of the segment keeps the ordinary Avro rules.
fn flush_ordinary(output: &mut String, ordinary: &mut String, after_hasanta: bool, after_km: bool) {
    if ordinary.is_empty() {
        return;
    }
    if ordinary.is_ascii() {
        if after_km {
            flush_after_km(output, ordinary);
            return;
        }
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

/// Converts the ordinary tail after `km`.
///
/// The ordinary stream still starts with the `m`; its Bengali `ম` is what
/// completes the emitted `ক` + hasanta. The official engine treats a
/// following vowel as a sign and most consonants as independent. A hasanta
/// before `r`, `w`, `y` or `z` is a phala/conjunct form and stays; elsewhere
/// it is removed so the consonant is independent.
fn flush_after_km(output: &mut String, ordinary: &mut String) {
    debug_assert!(ordinary.starts_with('m'));
    let converted = engine().convert(ordinary);
    let next = ordinary.as_bytes().get(1).copied();
    let keep_hasanta = matches!(next, Some(b'w' | b'r' | b'y' | b'z' | b'Y' | b'Z'));

    if keep_hasanta {
        output.push_str(&converted);
    } else if let Some(after_m) = converted.strip_prefix('ম') {
        if let Some(after_hasanta) = after_m.strip_prefix('\u{09CD}') {
            output.push('ম');
            output.push_str(after_hasanta);
        } else {
            output.push_str(&converted);
        }
    } else {
        output.push_str(&converted);
    }
    ordinary.clear();
}

/// Flushes the pending ordinary segment and appends one fixed Borno token.
///
/// A symbol or diacritic token ends any hasanta context: a vowel after it is
/// independent, not a dependent sign.
fn emit_token(
    output: &mut String,
    ordinary: &mut String,
    after_hasanta: &mut bool,
    after_km: &mut bool,
    text: &str,
) {
    flush_ordinary(output, ordinary, *after_hasanta, *after_km);
    output.push_str(text);
    *after_hasanta = false;
    *after_km = false;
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
    fn borno_escaping_follows_the_original_split() {
        assert_eq!(translate("facebook\\\\-er"), "facebook-এর");
        assert_eq!(translate("a\\b"), "আ\\ব");
        assert_eq!(translate("a\\\\b"), "aব");
        assert_eq!(translate("a\\\\\\b"), "a\\ব");
        assert_eq!(translate("a\\\\\\\\b"), "আ\\\\ব");
        assert_eq!(translate("k\\"), "ক\\");
        assert_eq!(translate("k\\\\"), "k");
        assert_eq!(translate("k\\\\\\"), "k\\");
        assert_eq!(translate("k\\\\\\\\"), "ক\\\\");
        assert_eq!(translate(r"a\\\\\b"), "a\\\\ব");
        assert_eq!(translate(r"a\\\\\\b"), "আ\\\\\\ব");
    }

    #[test]
    fn borno_symbols_and_diacritics_match_borno() {
        assert_eq!(translate("t``"), "ৎ");
        assert_eq!(translate("t``a"), "ৎআ");
        assert_eq!(translate("k`t"), "কত");
        assert_eq!(translate("THa"), "ৎআ");
        assert_eq!(translate("Xa"), "ৎআ");
        assert_eq!(translate("xxa"), "ঁআ");
        assert_eq!(translate("k./"), "ক\u{09BC}");
        assert_eq!(translate("k./a"), "ক\u{09BC}আ");
        assert_eq!(translate("./"), "\u{09BC}");
        assert_eq!(translate("``"), "`");
        assert_eq!(translate("t```"), "ৎ");
        assert_eq!(translate("t````"), "ৎ`");
    }

    #[test]
    fn a_period_pair_is_a_double_danda_and_numbers_keep_their_point() {
        assert_eq!(translate("."), "\u{0964}");
        assert_eq!(translate(".."), "\u{0965}");
        assert_eq!(translate("..."), ".");
        assert_eq!(translate("k.."), "\u{0995}\u{0965}");
        assert_eq!(translate("k..."), "\u{0995}.");
        assert_eq!(translate("k..a"), "\u{0995}\u{0965}\u{0986}");
        assert_eq!(translate("3.14"), "\u{09E9}\u{002E}\u{09E7}\u{09EA}");
    }

    #[test]
    fn the_official_km_conjunct_keeps_its_context() {
        assert_eq!(translate("km"), "ক্ম");
        assert_eq!(translate("kma"), "ক্মা");
        assert_eq!(translate("kmk"), "ক্মক");
        assert_eq!(translate("kmr"), "ক্ম্র");
        assert_eq!(translate("kmT"), "ক্মট");
    }

    #[test]
    fn text_that_is_already_bengali_passes_through() {
        // Not a nicety: `rupantor` 0.3 panics on multi-byte input, so this is
        // the guard that keeps a paste from aborting the host.
        assert_eq!(translate("বাংলা"), "বাংলা");
        assert_eq!(translate("ami বাংলা"), "ami বাংলা");
    }
}
