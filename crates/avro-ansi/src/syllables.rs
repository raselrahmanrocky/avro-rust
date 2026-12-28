//! Bengali syllable-cluster tokenizer and visual-order rearrangement.
//!
//! ANSI fonts (SutonnyMJ, Bijoy, BanglaPedia and the other V1–V7 tables) are
//! plain 8-bit typewriter fonts with no shaping engine. A dependent vowel that
//! sits to the left of its consonant in the Unicode text must therefore be
//! emitted before the consonant, and a split vowel (`ো`, `ৌ`) must be emitted
//! as its two parts around the consonant cluster.
//!
//! A canonical Bengali syllable cluster is
//!
//! ```text
//! [reph: র + ্]
//! + [base consonant / conjunct: C (+ ্ + C)*]
//! + [dependent vowel: া ি ী ু ূ ৃ ে ৈ ো ৌ]
//! + [modifiers: ঁ ং ঃ]
//! ```
//!
//! The tokenizer keeps the Delphi converter's behaviour for incomplete and
//! malformed input too: joiners that hang off a consonant stay with the
//! cluster, and a pre-base vowel does not jump across a modifier or another
//! non-consonant.

/// Bengali hasanta (virama).
const HASANTA: char = '\u{9cd}';
/// Zero-width joiner.
const ZWJ: char = '\u{200d}';
/// Zero-width non-joiner.
const ZWNJ: char = '\u{200c}';

/// E-kar, i-kar and oi-kar sit to the left of their consonant in the font.
const PRE_BASE_KARS: [char; 3] = ['\u{9c7}', '\u{9bf}', '\u{9c8}'];

/// One parsed syllable cluster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyllableCluster {
    /// The optional leading reph (`র + ্`).
    pub reph: Option<String>,
    /// The base consonant or conjunct, with any joiners.
    pub consonants: String,
    /// The dependent vowel sign attached to the cluster.
    pub kar: Option<char>,
    /// The trailing `ঁ`, `ং`, `ঃ` modifiers.
    pub modifiers: String,
}

/// One item from the tokenizer: a cluster or a code point that starts none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    /// A syllable cluster.
    Cluster(SyllableCluster),
    /// Any other code point (space, digit, punctuation, a stray kar, …).
    Other(char),
}

/// Whether `c` is one of the Bengali consonants a cluster can start with.
#[must_use]
fn is_consonant(c: char) -> bool {
    matches!(
        c,
        '\u{995}'..='\u{9b9}' | '\u{9ce}' | '\u{9dc}' | '\u{9dd}' | '\u{9df}'
    )
}

/// Whether `c` joins consonants into one cluster.
#[must_use]
fn is_joiner(c: char) -> bool {
    matches!(c, HASANTA | ZWJ | ZWNJ)
}

/// Whether `c` is a dependent vowel sign (kar).
#[must_use]
fn is_dependent_vowel(c: char) -> bool {
    matches!(
        c,
        '\u{9be}'..='\u{9c4}' | '\u{9c7}' | '\u{9c8}' | '\u{9cb}' | '\u{9cc}'
    )
}

/// Whether `c` is a chandrabindu, anusvara or visarga.
#[must_use]
fn is_modifier(c: char) -> bool {
    matches!(c, '\u{981}' | '\u{982}' | '\u{983}')
}

/// Splits Bengali text into syllable clusters and other code points.
#[must_use]
pub fn tokenize(text: &str) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        match parse_cluster(&chars, index) {
            Some((next, cluster)) => {
                tokens.push(Token::Cluster(cluster));
                index = next;
            }
            None => {
                tokens.push(Token::Other(chars[index]));
                index += 1;
            }
        }
    }
    tokens
}

/// Parses one cluster starting at `start`, with the next unread index.
fn parse_cluster(chars: &[char], start: usize) -> Option<(usize, SyllableCluster)> {
    let len = chars.len();
    let mut pos = start;
    let mut chain = String::new();

    // Leading joiners are part of the chain: the Delphi reordering moves a
    // pre-base kar in front of them when one follows.
    while pos < len && is_joiner(chars[pos]) {
        chain.push(chars[pos]);
        pos += 1;
    }

    if pos < len && is_consonant(chars[pos]) {
        chain.push(chars[pos]);
        pos += 1;
        loop {
            let mut next = pos;
            while next < len && is_joiner(chars[next]) {
                next += 1;
            }
            if next > pos && next < len && is_consonant(chars[next]) {
                for &ch in &chars[pos..=next] {
                    chain.push(ch);
                }
                pos = next + 1;
            } else {
                // A dangling hasanta or joiner belongs to the cluster too.
                for &ch in &chars[pos..next] {
                    chain.push(ch);
                }
                pos = next;
                break;
            }
        }
    }

    if chain.is_empty() {
        return None;
    }

    let (reph, consonants) = if chain.starts_with("\u{9b0}\u{9cd}") {
        let mut chars = chain.chars();
        let mut reph = String::new();
        if let Some(ch) = chars.next() {
            reph.push(ch);
        }
        if let Some(ch) = chars.next() {
            reph.push(ch);
        }
        (Some(reph), chars.collect())
    } else {
        (None, chain)
    };

    let kar = if pos < len && is_dependent_vowel(chars[pos]) {
        let kar = chars[pos];
        pos += 1;
        Some(kar)
    } else {
        None
    };

    let mut modifiers = String::new();
    while pos < len && is_modifier(chars[pos]) {
        modifiers.push(chars[pos]);
        pos += 1;
    }

    Some((
        pos,
        SyllableCluster {
            reph,
            consonants,
            kar,
            modifiers,
        },
    ))
}

/// Emits one cluster in the visual order a typewriter ANSI font expects.
fn emit_cluster(cluster: &SyllableCluster, out: &mut String) {
    let (pre_base, post_base) = match cluster.kar {
        Some('\u{9cb}') => (Some('\u{9c7}'), Some('\u{9be}')),
        Some('\u{9cc}') => (Some('\u{9c7}'), Some('\u{9d7}')),
        Some(kar) if PRE_BASE_KARS.contains(&kar) => (Some(kar), None),
        Some(kar) => (None, Some(kar)),
        None => (None, None),
    };

    if let Some(kar) = pre_base {
        out.push(kar);
    }
    if let Some(reph) = &cluster.reph {
        out.push_str(reph);
    }
    out.push_str(&cluster.consonants);
    if let Some(kar) = post_base {
        out.push(kar);
    }
    out.push_str(&cluster.modifiers);
}

/// Rearranges pre-base kars and split vowels into visual order.
///
/// `ো` becomes `ে` before the cluster and `া` after it; `ৌ` becomes `ে` before
/// the cluster and `ৗ` after it. A pre-base `ে`, `ি` or `ৈ` moves in front of
/// its consonant cluster. This is the intermediate Unicode the rest of the
/// Delphi converter stages expect, so the stages after it keep working on the
/// same names.
#[must_use]
pub(crate) fn rearrange_kars(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for token in tokenize(text) {
        match token {
            Token::Cluster(cluster) => emit_cluster(&cluster, &mut out),
            Token::Other('\u{9cb}') => out.push_str("\u{9c7}\u{9be}"),
            Token::Other('\u{9cc}') => out.push_str("\u{9c7}\u{9d7}"),
            Token::Other(ch) => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visual(text: &str) -> String {
        rearrange_kars(text)
    }

    #[test]
    fn clusters_split_kars_and_modifiers() {
        let tokens = tokenize("কেঁদে");
        assert_eq!(tokens.len(), 2);
        let Token::Cluster(first) = &tokens[0] else {
            panic!("expected a cluster");
        };
        assert_eq!(first.reph, None);
        assert_eq!(first.consonants, "ক");
        assert_eq!(first.kar, Some('ে'));
        assert_eq!(first.modifiers, "ঁ");
    }

    #[test]
    fn pre_base_and_split_vowels_move_to_visual_order() {
        assert_eq!(visual("কে"), "েক");
        assert_eq!(visual("মোদের"), "েমােদর");
        assert_eq!(visual("কেঁদে"), "েকঁেদ");
        assert_eq!(visual("স্কে"), "েস্ক");
        assert_eq!(visual("র্কে"), "ের্ক");
        assert_eq!(visual("কৈ"), "ৈক");
        assert_eq!(visual("হৈচৈ"), "ৈহৈচ");
        assert_eq!(visual("কোঁ"), "েকাঁ");
        assert_eq!(visual("কৌ"), "েকৗ");
    }

    #[test]
    fn malformed_input_keeps_the_delphi_order() {
        // A modifier before the kar is a boundary; the kar stays after it.
        assert_eq!(visual("কঁে"), "কঁে");
        // Dangling hasanta and joiners stay with the cluster.
        assert_eq!(visual("ক্ি"), "িক্");
        assert_eq!(visual("ক্‌ত"), "ক্‌ত");
        assert_eq!(visual("েক"), "েক");
    }
}
