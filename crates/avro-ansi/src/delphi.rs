//! `TUnicodeToBijoy2000.Convert`, ported stage by stage.
//!
//! The shipped app converts through `clsUnicodeToBijoy2000` (MPL-2.0), not
//! through `poriborton`, and the two do not agree on every row: the port here
//! follows the Delphi table and the Delphi stage order, and
//! `tests/delphi_converter.rs` holds it to the bytes the real converter returned
//! for 238 captured strings.
//!
//! Every rule section of a mapping file is live here: `VowelRules` (the pre,
//! main and post kar passes), `ConsonantGroups` and `RaPhalaGroups` (the group
//! match), `RfolaRules` (the r-phala choice with its half-form and context
//! variants), the full-form lists, `KarCorrections` and the post replacements
//! the `GroupKarCorrections` rows expand into. With the built-in table those
//! sections are empty, so the passes are no-ops and the r-phala falls back to
//! its hard-coded glyph choice, exactly as the shipped default does.
//! A backspace toggle needs interactive state; a single-shot conversion has
//! none, so a toggle mapping resolves to its main `value`.
//!
//! `plan.md` maps each section to the stage below.
//!
//! Every stage is a pass over the whole string, the way `ReplaceStr` works in
//! the Pascal: global, left to right, never overlapping.

use std::collections::HashMap;

use crate::mapping::{Mapping, VowelMapping, VowelRule, has_hasanta_before};

/// Bengali hasanta (virama).
const HASANTA: char = '\u{9cd}';
/// Zero-width joiner.
const ZWJ: char = '\u{200d}';
/// Zero-width non-joiner.
const ZWNJ: char = '\u{200c}';
/// Bengali nukta.
const NUKTA: char = '\u{9bc}';

/// Several characters, or strings, as one string: what a stage looks for
/// or writes.
macro_rules! joined {
    ($($part:expr),+ $(,)?) => {
        [$($part.to_string()),+].concat()
    };
}

/// The entry a stage asks for by name; `""` when the table has no such row.
fn glyph<'a>(m: &'a Mapping, name: &str) -> &'a str {
    m.glyph(name)
}

/// Whether `c` is one of the Bengali consonants the reordering rules single out.
fn is_pure_consonant(c: char) -> bool {
    matches!(
        c,
        '\u{995}'..='\u{9b9}' | '\u{9ce}' | '\u{9dc}' | '\u{9dd}' | '\u{9df}'
    )
}

/// `IsVowel`: the independent vowel letters, not the kars.
fn is_vowel(c: char) -> bool {
    matches!(
        c,
        '\u{985}'
            | '\u{986}'
            | '\u{987}'
            | '\u{988}'
            | '\u{989}'
            | '\u{98a}'
            | '\u{98b}'
            | '\u{98f}'
            | '\u{990}'
            | '\u{993}'
            | '\u{994}'
    )
}

/// `BaseLineRightCharacter`: consonants (and resolved conjuncts) whose baseline
/// extends right, which decides which L second-half form is used.
fn baseline_right(m: &Mapping, c: char) -> bool {
    matches!(
        c,
        '\u{996}'
            | '\u{997}'
            | '\u{998}'
            | '\u{9a3}'
            | '\u{9a5}'
            | '\u{9a6}'
            | '\u{9a7}'
            | '\u{9a8}'
            | '\u{9aa}'
            | '\u{9ac}'
            | '\u{9ae}'
            | '\u{9af}'
            | '\u{9b0}'
            | '\u{9b2}'
            | '\u{9b6}'
            | '\u{9b7}'
            | '\u{9b8}'
            | '\u{9b9}'
            | '\u{9df}'
    ) || [
        "A_K_Ss_M", "A_K_M", "A_K_Ss", "A_K_S", "A_G_G", "A_G_D", "A_G_Dh", "A_NGA_G", "A_T_Th",
        "A_T_M", "A_D_D", "A_D_Dh", "A_D_B", "A_D_M", "A_N_Tth", "A_N_Dh", "A_N_S", "A_P_P",
        "A_P_S", "A_B_D", "A_B_Dh", "A_Bh_R", "A_M_N", "A_L_G", "A_L_P", "A_Ss_Nn", "A_S_Kh",
        "A_S_N", "A_H_N", "A_H_M", "A_Rr_G",
    ]
    .iter()
    .any(|name| glyph(m, name) == c.to_string())
}

/// `ApplyVowelKars`: the three post-base kars get their held-names first form
/// (the vowel rules that would pick another are empty in the default table).
fn apply_vowel_kars(m: &Mapping, text: &str, toggles: &HashMap<String, bool>) -> String {
    let mut out = text.to_owned();
    if !m.vowel_rules.is_empty() {
        out = apply_vowel_pass(m, &out, "", toggles);
    }
    for (kar, name) in [
        ('\u{9c1}', "A_UKar1"),
        ('\u{9c2}', "A_UUKar1"),
        ('\u{9c3}', "A_RRIKar1"),
    ] {
        out = out.replace(kar, glyph(m, name));
    }
    out
}

/// `ApplyRuleForKar` over the three post-base kars, for one phase.
fn apply_vowel_pass(
    m: &Mapping,
    text: &str,
    phase: &str,
    toggles: &HashMap<String, bool>,
) -> String {
    let mut out = text.to_owned();
    for kar in ['\u{9c1}', '\u{9c2}', '\u{9c3}'] {
        let Some(rule) = m.vowel_rule(kar) else {
            continue;
        };
        out = apply_rule_for_kar(m, &out, rule, phase, toggles);
    }
    out
}

/// The form one kar takes at `kar_pos`: the mapping the cluster picks, or the
/// rule's default when nothing matches or the mapping belongs to another phase.
fn resolve_kar(
    m: &Mapping,
    out: &[char],
    kar_pos: usize,
    rule: &VowelRule,
    phase: &str,
    occurrence: usize,
    toggles: &HashMap<String, bool>,
) -> String {
    let Some((len, hit)) = find_best_cluster(m, out, kar_pos, rule) else {
        return rule.default.clone();
    };
    if !phase.is_empty() && !hit.process.is_empty() && hit.process != phase {
        return rule.default.clone();
    }
    let use_alt = if hit.toggle_backspace {
        let cluster: String = out[kar_pos - len..kar_pos].iter().collect();
        let key = format!("{}|{}|{}", cluster, rule.kar, occurrence);
        toggles.get(&key).copied().unwrap_or(false)
    } else {
        false
    };
    if use_alt && !hit.alt.is_empty() {
        hit.alt.clone()
    } else {
        hit.value.clone()
    }
}

/// `FindBestClusterMatch`: the longest cluster a rule knows, ending at the kar.
fn find_best_cluster<'a>(
    m: &Mapping,
    text: &[char],
    kar_pos: usize,
    rule: &'a VowelRule,
) -> Option<(usize, &'a VowelMapping)> {
    if kar_pos == 0 {
        return None;
    }
    let mut context_end = kar_pos - 1;
    let mut preceding = text[context_end];
    // A z-phala in front of the kar is not the consonant the rules match.
    if preceding == '\u{9af}' && kar_pos >= 2 && text[kar_pos - 2] == HASANTA {
        if kar_pos < 3 {
            return None;
        }
        context_end = kar_pos - 3;
        preceding = text[context_end];
    }

    let mut best: Option<(usize, &VowelMapping)> = None;
    for mapping in &rule.mappings {
        let consonants: Vec<char> = mapping.consonants.chars().collect();
        if consonants.is_empty() {
            continue;
        }
        let mut len = 0;
        if consonants.len() == 1
            && preceding == consonants[0]
            && !has_hasanta_before(text, kar_pos - 1)
        {
            len = 1;
        } else {
            let found = m.group_match_len(text, context_end, &mapping.consonants);
            if found > 0 {
                len = if mapping.match_mode == 1 { 1 } else { found };
            }
        }
        if len > best.map_or(0, |(len, _)| len) {
            best = Some((len, mapping));
        }
    }
    best
}

/// `ApplyRuleForKar`: one kar, left to right, each occurrence resolved against
/// the text built so far.
fn apply_rule_for_kar(
    m: &Mapping,
    text: &str,
    rule: &VowelRule,
    phase: &str,
    toggles: &HashMap<String, bool>,
) -> String {
    // The post pass revisits the glyph the main pass emitted, so it searches
    // for the rule's default form instead of the kar itself.
    let search = if phase == "post" {
        rule.default.chars().next()
    } else {
        rule.kar.chars().next()
    };
    let Some(search) = search else {
        return text.to_owned();
    };

    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<char> = Vec::with_capacity(chars.len() + 8);
    let mut occurrence = 0usize;
    for ch in chars {
        if ch == search {
            occurrence += 1;
            out.extend(resolve_kar(m, &out, out.len(), rule, phase, occurrence, toggles).chars());
        } else {
            out.push(ch);
        }
    }
    out.into_iter().collect()
}

/// The registry rows `PrepareActiveReplacements` turns into the replacement
/// list: numbers, three symbols, four special consonants and every full form.
fn replacement_rows(m: &Mapping) -> Vec<(String, String)> {
    let mut rows = m.derived_full_forms();
    for row in &m.full_form_replacements {
        if !rows.contains(row) {
            rows.push(row.clone());
        }
    }
    rows.sort_by(|left, right| {
        right
            .0
            .chars()
            .count()
            .cmp(&left.0.chars().count())
            .then_with(|| {
                let left_ra = left.0.ends_with('\u{9b0}');
                let right_ra = right.0.ends_with('\u{9b0}');
                right_ra.cmp(&left_ra)
            })
    });
    rows
}

/// `ApplyKarInclusiveFullForms`'s list: the rows whose key ends in a
/// u/u-u/rri kar, longest key first. They run before the vowel pass and are
/// **not** part of `ReplaceFullForms`.
fn kar_rows(rows: &[(String, String)]) -> Vec<(String, String)> {
    let mut kar: Vec<(String, String)> = rows
        .iter()
        .filter(|(bengali, _)| {
            bengali.ends_with('\u{9c1}')
                || bengali.ends_with('\u{9c2}')
                || bengali.ends_with('\u{9c3}')
        })
        .cloned()
        .collect();
    kar.sort_by_key(|row| std::cmp::Reverse(row.0.chars().count()));
    kar
}

/// `ActiveReplacements`: every row that is not kar-inclusive. `ReplaceFullForms`
/// runs this list only; the kar-ending rows belong to the earlier pass.
fn active_rows(rows: &[(String, String)]) -> Vec<(String, String)> {
    rows.iter()
        .filter(|(bengali, _)| {
            !(bengali.ends_with('\u{9c1}')
                || bengali.ends_with('\u{9c2}')
                || bengali.ends_with('\u{9c3}'))
        })
        .cloned()
        .collect()
}

fn apply<'a>(text: &str, rows: impl IntoIterator<Item = &'a (String, String)>) -> String {
    let mut out = text.to_owned();
    for (from, to) in rows {
        if out.contains(from.as_str()) {
            out = out.replace(from.as_str(), to);
        }
    }
    out
}

/// `ApplyKarInclusiveFullForms`.
fn kar_inclusive_full_forms(m: &Mapping, text: &str) -> String {
    let active = replacement_rows(m);
    let rows = kar_rows(&active);
    apply(text, &rows)
}

/// `DeNormalize`.
fn de_normalize(text: &str) -> String {
    let mut out = text.replace(joined!('\u{9af}', NUKTA).as_str(), "\u{9df}");
    out = out.replace(joined!('\u{9a1}', NUKTA).as_str(), "\u{9dc}");
    out = out.replace(joined!('\u{9a2}', NUKTA).as_str(), "\u{9dd}");

    // Runs of three or more hasantas collapse to a pair.
    let mut collapsed = String::with_capacity(out.len());
    let mut chars = out.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == HASANTA {
            let mut run = 1;
            while chars.peek() == Some(&HASANTA) {
                chars.next();
                run += 1;
            }
            for _ in 0..run.min(2) {
                collapsed.push(HASANTA);
            }
        } else {
            collapsed.push(ch);
        }
    }

    let za = joined!(HASANTA, '\u{9af}', HASANTA, '\u{9b0}');
    let ra = joined!(HASANTA, '\u{9b0}', HASANTA, '\u{9af}');
    collapsed.replace(&za, &ra)
}

/// `ReplaceNumbers`.
fn replace_numbers(m: &Mapping, text: &str) -> String {
    let digits = [
        ('\u{9e6}', "A_0"),
        ('\u{9e7}', "A_1"),
        ('\u{9e8}', "A_2"),
        ('\u{9e9}', "A_3"),
        ('\u{9ea}', "A_4"),
        ('\u{9eb}', "A_5"),
        ('\u{9ec}', "A_6"),
        ('\u{9ed}', "A_7"),
        ('\u{9ee}', "A_8"),
        ('\u{9ef}', "A_9"),
    ];
    let mut out = text.to_owned();
    for (digit, name) in digits {
        out = out.replace(digit, glyph(m, name));
    }
    out
}

/// `ReArrangeKars`: split o-kar and ou-kar, then move a pre-base kar in front of
/// the consonant it belongs to.
fn rearrange_kars(text: &str) -> String {
    let mut out = text.replace('\u{9cb}', "\u{9c7}\u{9be}");
    out = out.replace('\u{9cc}', "\u{9c7}\u{9d7}");
    if out.is_empty() {
        return out;
    }

    let chars: Vec<char> = out.chars().collect();
    let mut reversed: Vec<char> = Vec::with_capacity(chars.len() + chars.len() / 4);
    let mut pending: Option<char> = None;

    for index in (0..chars.len()).rev() {
        let ch = chars[index];
        if ch == '\u{9c7}' || ch == '\u{9bf}' || ch == '\u{9c8}' {
            if let Some(held) = pending {
                reversed.push(held);
            }
            pending = Some(ch);
            continue;
        }
        let Some(held) = pending else {
            reversed.push(ch);
            continue;
        };
        if !is_pure_consonant(ch) && ch != HASANTA && ch != ZWJ && ch != ZWNJ {
            reversed.push(held);
            pending = None;
            reversed.push(ch);
        } else if ch == HASANTA || ch == ZWJ || ch == ZWNJ {
            reversed.push(ch);
        } else if is_pure_consonant(ch) {
            let before_is_joiner = index > 0
                && (chars[index - 1] == HASANTA
                    || chars[index - 1] == ZWJ
                    || chars[index - 1] == ZWNJ);
            if before_is_joiner {
                reversed.push(ch);
            } else {
                reversed.push(ch);
                reversed.push(held);
                pending = None;
            }
        }
    }
    if let Some(held) = pending {
        reversed.push(held);
    }
    reversed.into_iter().rev().collect()
}

/// `ReArrangeReph`: move a reph behind the syllable it belongs to.
fn rearrange_reph(m: &Mapping, text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let len = chars.len();
    if len < 3 {
        return text.to_owned();
    }

    let mut out = String::with_capacity(text.len() + 8);
    let mut pending = false;
    let mut index = 0;

    while index < len {
        let ch = chars[index];
        let movable = {
            let mut movable = false;
            // A reph is movable only when something follows its hasanta:
            // at the end of the word it is a ra-phala that stays put.
            if index + 2 < len {
                let after_hasanta = index > 0 && chars[index - 1] == HASANTA;
                if !after_hasanta && ch == '\u{9b0}' && chars[index + 1] == HASANTA {
                    movable = !matches!(chars[index + 2], ' ' | '\r');
                }
            }
            movable
        };

        if movable {
            pending = true;
            index += 2;
            continue;
        }

        out.push(ch);
        if pending {
            let next_is_hasanta = chars.get(index + 1) == Some(&HASANTA);
            if is_vowel(ch) {
                // Keep moving past the vowel.
            } else if next_is_hasanta {
                // Keep moving past a phala.
            } else if ch != HASANTA && ch != ZWJ && ch != ZWNJ {
                out.push_str(glyph(m, "A_Reph"));
                pending = false;
            }
        }
        index += 1;
    }

    if pending {
        out.push_str(glyph(m, "A_Reph"));
    }
    out
}

/// `ReplaceFullForms` over `ActiveReplacements` (the non-kar rows).
fn replace_full_forms(m: &Mapping, text: &str) -> String {
    let rows = replacement_rows(m);
    apply(text, &active_rows(&rows))
}

/// The precomposed conjunct glyphs the engine path always applies.
///
/// The built-in typing pipeline skips the full-form table, so these three
/// conjuncts would only be assembled from half forms. Applying their mapped
/// ligatures here keeps `হ্ম`, `ম্ম` and `দ্দ` as one table glyph while the
/// rest of the captured engine stream stays unchanged.
fn engine_conjunct_ligatures(m: &Mapping, text: &str) -> String {
    let mut out = text.to_owned();
    for (bengali, name) in [
        ("\u{9b9}\u{9cd}\u{9ae}", "A_H_M"),
        ("\u{9ae}\u{9cd}\u{9ae}", "A_M_M"),
        ("\u{9a6}\u{9cd}\u{9a6}", "A_D_D"),
    ] {
        let glyph = glyph(m, name);
        if !glyph.is_empty() {
            out = out.replace(bengali, glyph);
        }
    }
    out
}

/// `ReplaceKarsVowels`: the two forms of the e-kar and oi-kar depend on what is
/// in front of them, then the remaining kars and the independent vowels.
fn replace_kars_vowels(m: &Mapping, text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '\u{9c7}' => {
                let word_start = out.is_empty()
                    || matches!(out.chars().next_back(), Some(' ' | '\r' | '\n' | '\t'));
                out.push_str(glyph(m, if word_start { "A_EKar1" } else { "A_EKar2" }));
            }
            '\u{9c8}' => {
                let word_start = out.is_empty()
                    || matches!(out.chars().next_back(), Some(' ' | '\r' | '\n' | '\t'));
                out.push_str(glyph(m, if word_start { "A_OIKar1" } else { "A_OIKar2" }));
            }
            other => out.push(other),
        }
    }

    let pairs = [
        ('\u{9be}', "A_AAKar"),
        ('\u{9bf}', "A_IKar"),
        ('\u{9c0}', "A_IIKar"),
        ('\u{9d7}', "A_OUKar"),
        ('\u{985}', "A_A"),
        ('\u{986}', "A_AA"),
        ('\u{987}', "A_I"),
        ('\u{988}', "A_II"),
        ('\u{989}', "A_U"),
        ('\u{98a}', "A_UU"),
        ('\u{98b}', "A_RRI"),
        ('\u{98f}', "A_E"),
        ('\u{990}', "A_OI"),
        ('\u{993}', "A_O"),
        ('\u{994}', "A_OU"),
    ];
    for (bengali, name) in pairs {
        out = out.replace(bengali, glyph(m, name));
    }
    out
}

/// `ConvertRFola_ZFola_Hasanta`.
fn r_fola_z_fola_hasanta(m: &Mapping, text: &str) -> String {
    let mut out = text.replace("\u{9cd}\u{9af}", glyph(m, "A_ZFola"));
    out = out.replace("\u{9cd}\u{200c}", glyph(m, "A_Hasanta"));

    let chars: Vec<char> = out.chars().collect();
    let mut built: Vec<char> = Vec::with_capacity(chars.len() + 8);
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == HASANTA && chars.get(index + 1) == Some(&'\u{9b0}') {
            let prev = built.last().copied().unwrap_or('\0');
            let c2 = if built.len() >= 2 {
                built[built.len() - 2]
            } else {
                '\0'
            };
            let c3 = if built.len() >= 3 {
                built[built.len() - 3]
            } else {
                '\0'
            };
            let half_form = c2 == HASANTA;
            let (value, take) = rfola_rule(m, &built, prev, c3, half_form).unwrap_or_else(|| {
                let (value, take) = r_fola_glyph(m, prev, c3, half_form);
                (value.to_owned(), take)
            });
            let take = take.min(built.len());
            built.truncate(built.len() - take);
            built.extend(value.chars());
            index += 2;
        } else {
            built.push(chars[index]);
            index += 1;
        }
    }
    built.into_iter().collect()
}

/// The longest `ConsonantGroups` entry of `group` that ends the output
/// (`MatchTailGroup`).
fn match_tail_group(m: &Mapping, out: &[char], group: &str) -> usize {
    let Some(entries) = m.consonant_groups.get(group) else {
        return 0;
    };
    let mut best = 0;
    for entry in entries {
        let entry: Vec<char> = entry.chars().collect();
        if entry.is_empty() || entry.len() > out.len() {
            continue;
        }
        if out[out.len() - entry.len()..] == entry[..] {
            best = best.max(entry.len());
        }
    }
    best
}

/// `CharInGroup`: whether one glyph is a member of a group, in either map.
/// The name `default` always matches and the empty name never does, as in
/// Delphi.
fn char_in_group(m: &Mapping, ch: char, group: &str) -> bool {
    if group.is_empty() {
        return false;
    }
    if group == "default" {
        return true;
    }
    let glyph = ch.to_string();
    let member = |map: &HashMap<String, Vec<String>>| {
        map.get(group)
            .is_some_and(|entries| entries.contains(&glyph))
    };
    member(&m.ansi_groups) || member(&m.consonant_groups)
}

/// `MatchRfola` over the file's `RfolaRules`: the first rule whose consonant
/// group ends the output picks the glyph (and the context group can pick the
/// variant). `None` leaves the fallback table in charge.
fn rfola_rule(
    m: &Mapping,
    out: &[char],
    _prev: char,
    third: char,
    half_form: bool,
) -> Option<(String, usize)> {
    for rule in &m.rfola_rules {
        if match_tail_group(m, out, &rule.consonants) == 0 {
            continue;
        }
        if !rule.context_group.is_empty()
            && half_form
            && third != '\0'
            && char_in_group(m, third, &rule.context_group)
        {
            return Some((rule.context_value.clone(), 0));
        }
        if rule.replace_len > 2 {
            let value = if half_form && !rule.half_value.is_empty() {
                &rule.half_value
            } else {
                &rule.value
            };
            return Some((value.clone(), rule.replace_len - 2));
        }
        return Some((rule.value.clone(), 0));
    }
    None
}

/// Which r-phala glyph replaces a `্র`, and how far back into the output it
/// reaches — the fallback table in `MatchRfola`, with no `RfolaRules` loaded.
fn r_fola_glyph(m: &Mapping, prev: char, third: char, half_form: bool) -> (&str, usize) {
    let kt = glyph(m, "A_K_T").chars().next().unwrap_or('\0');
    let tt = glyph(m, "A_T_T").chars().next().unwrap_or('\0');
    let pt = glyph(m, "A_P_T").chars().next().unwrap_or('\0');
    if matches!(prev, '\u{9aa}' | '\u{997}' | '\u{9b6}') {
        (glyph(m, "A_RFola_3"), 0)
    } else if prev == '\u{9ad}' {
        (
            if half_form {
                glyph(m, "A_BH_R_2H")
            } else {
                glyph(m, "A_Bh_R")
            },
            1,
        )
    } else if prev == '\u{995}' {
        (
            if half_form {
                glyph(m, "A_K_R_2H")
            } else {
                glyph(m, "A_K_R")
            },
            1,
        )
    } else if prev == '\u{9a4}' {
        if half_form {
            if matches!(third, '\u{995}' | '\u{9a4}') {
                (glyph(m, "A_RFola_2"), 0)
            } else {
                (glyph(m, "A_T_R_2H"), 1)
            }
        } else {
            (glyph(m, "A_T_R"), 1)
        }
    } else if prev == kt || prev == tt || prev == pt || prev == '\u{9ab}' {
        (glyph(m, "A_RFola_2"), 0)
    } else {
        (glyph(m, "A_RFola_1"), 0)
    }
}

/// Runs `stage` with a trailing hasanta removed, then puts it back.
fn with_trailing_hasanta_held(text: &str, stage: impl Fn(&str) -> String) -> String {
    match text.strip_suffix(HASANTA) {
        Some(head) => {
            let mut out = stage(head);
            out.push(HASANTA);
            out
        }
        None => stage(text),
    }
}

/// `FirstHalfForms`.
fn first_half_forms(m: &Mapping, text: &str) -> String {
    let mut out = text.to_owned();
    for (bengali, name) in [
        ('\u{9ae}', "A_M_1H"),
        ('\u{9b7}', "A_Ss_1H"),
        ('\u{99a}', "A_C_1H"),
        ('\u{999}', "A_NGA_1H"),
        ('\u{9b8}', "A_S_1H_1"),
    ] {
        let from = joined!(bengali, HASANTA);
        let to = joined!(glyph(m, name), &HASANTA.to_string());
        out = out.replace(&from, &to);
    }

    // d + hasanta: two different first-half forms depending on what follows.
    let chars: Vec<char> = out.chars().collect();
    let mut built = String::with_capacity(out.len() + 8);
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '\u{9a6}' && chars.get(index + 1) == Some(&HASANTA) {
            let next = chars.get(index + 2).copied();
            built.push_str(glyph(
                m,
                if next == Some('\u{997}') {
                    "A_D_1H_1"
                } else {
                    "A_D_1H_2"
                },
            ));
            built.push(HASANTA);
            index += 2;
        } else {
            built.push(chars[index]);
            index += 1;
        }
    }

    // n + hasanta: the first-half n depends on the consonant after it.
    let chars: Vec<char> = built.chars().collect();
    let mut out = String::with_capacity(built.len() + 8);
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '\u{9a8}' && chars.get(index + 1) == Some(&HASANTA) {
            let next = chars.get(index + 2).copied();
            let t_r_2h = glyph(m, "A_T_R_2H").chars().next();
            let t_ukar_2h = glyph(m, "A_T_UKar_2H").chars().next();
            if matches!(next, Some('\u{9a4}' | '\u{9a5}' | '\u{9b2}' | '\u{9ac}'))
                || next == t_r_2h
                || next == t_ukar_2h
            {
                out.push_str(glyph(m, "A_N_1H_1"));
            } else if matches!(next, Some('\u{9ae}' | '\u{9a8}')) {
                out.push_str(glyph(m, "A_N"));
            } else {
                out.push_str(glyph(m, "A_N_1H_2"));
            }
            out.push(HASANTA);
            index += 2;
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    out
}

/// `SecondHalfForms`.
fn second_half_forms(m: &Mapping, text: &str) -> String {
    let mut out = text.to_owned();
    for (bengali, name) in [
        ('\u{9ad}', "A_BH_2H"),
        ('\u{9a4}', "A_T_2H"),
        ('\u{9a5}', "A_Th_2H"),
        ('\u{995}', "A_K_2H"),
        ('\u{9aa}', "A_P_2H"),
    ] {
        let from = joined!(HASANTA, bengali);
        out = out.replace(&from, glyph(m, name));
    }

    out = scan_second_half(m, &out, '\u{9ac}', |prev| match prev {
        '\u{9b8}' | '\u{9b7}' | '\u{9ae}' | '\u{9a8}' | '\u{9a6}' => glyph(m, "A_B_2H_1"),
        '\u{9a7}' | '\u{9ac}' | '\u{9b9}' => glyph(m, "A_B_2H_4"),
        '\u{9b6}' | '\u{997}' | '\u{9aa}' => glyph(m, "A_B_2H_3"),
        other => {
            if [
                glyph(m, "A_M_1H"),
                glyph(m, "A_Ss_1H"),
                glyph(m, "A_S_1H_1"),
                glyph(m, "A_N_1H_1"),
                glyph(m, "A_D_1H_2"),
            ]
            .iter()
            .any(|name| name.starts_with(other))
            {
                glyph(m, "A_B_2H_1")
            } else {
                glyph(m, "A_B_2H_2")
            }
        }
    });

    out = scan_second_half(m, &out, '\u{9ae}', |prev| match prev {
        '\u{987}' => glyph(m, "A_M"),
        other => {
            if [
                glyph(m, "A_M_1H"),
                glyph(m, "A_Ss_1H"),
                glyph(m, "A_C_1H"),
                glyph(m, "A_S_1H_1"),
                glyph(m, "A_D_1H_2"),
                glyph(m, "A_N_1H_1"),
                glyph(m, "A_N_1H_2"),
            ]
            .iter()
            .any(|name| name.starts_with(other))
            {
                glyph(m, "A_M_2H_2")
            } else {
                glyph(m, "A_M_2H_1")
            }
        }
    });

    out = scan_second_half(m, &out, '\u{9b2}', |prev| {
        if baseline_right(m, prev) {
            glyph(m, "A_L_2H_3")
        } else {
            glyph(m, "A_L_2H_1")
        }
    });

    out = out.replace(&joined!(HASANTA, '\u{9a3}'), glyph(m, "A_Nn_2H_1"));
    out.replace(&joined!(HASANTA, '\u{9a8}'), glyph(m, "A_Nn_2H_2"))
}

/// One of the three `ScanX2H` passes: `hasanta + consonant` becomes the glyph
/// `pick` chooses from the character already in front of it.
fn scan_second_half<'a>(
    _m: &'a Mapping,
    text: &str,
    consonant: char,
    pick: impl Fn(char) -> &'a str,
) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 8);
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == HASANTA && chars.get(index + 1) == Some(&consonant) {
            let prev = out.chars().next_back().unwrap_or('\0');
            out.push_str(pick(prev));
            index += 2;
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    out
}

/// `Consonants`.
fn consonants(m: &Mapping, text: &str) -> String {
    let pairs = [
        ('\u{995}', "A_K"),
        ('\u{996}', "A_Kh"),
        ('\u{997}', "A_G"),
        ('\u{998}', "A_Gh"),
        ('\u{999}', "A_NGA"),
        ('\u{99a}', "A_C"),
        ('\u{99b}', "A_Ch"),
        ('\u{99c}', "A_J"),
        ('\u{99d}', "A_Jh"),
        ('\u{99e}', "A_NYA"),
        ('\u{99f}', "A_Tt"),
        ('\u{9a0}', "A_Tth"),
        ('\u{9a1}', "A_Dd"),
        ('\u{9a2}', "A_Ddh"),
        ('\u{9a3}', "A_Nn"),
        ('\u{9a4}', "A_T"),
        ('\u{9a5}', "A_Th"),
        ('\u{9a6}', "A_D"),
        ('\u{9a7}', "A_Dh"),
        ('\u{9a8}', "A_N"),
        ('\u{9aa}', "A_P"),
        ('\u{9ab}', "A_Ph"),
        ('\u{9ac}', "A_B"),
        ('\u{9ad}', "A_Bh"),
        ('\u{9ae}', "A_M"),
        ('\u{9af}', "A_Z"),
        ('\u{9b0}', "A_R"),
        ('\u{9b2}', "A_L"),
        ('\u{9b6}', "A_Sh"),
        ('\u{9b7}', "A_SS"),
        ('\u{9b8}', "A_S"),
        ('\u{9b9}', "A_H"),
        ('\u{9df}', "A_Y"),
        ('\u{9dc}', "A_RR"),
        ('\u{9dd}', "A_RRH"),
        ('\u{9ce}', "A_Khandata"),
        ('\u{982}', "A_Anushar"),
        ('\u{983}', "A_Bisharga"),
        ('\u{981}', "A_Chandra"),
        ('\u{964}', "A_Dari"),
    ];
    let mut out = text.to_owned();
    for (bengali, name) in pairs {
        out = out.replace(bengali, glyph(m, name));
    }
    out
}

/// `FinalTouch`.
fn final_touch(m: &Mapping, text: &str) -> String {
    let mut out = text.replace(&joined!(HASANTA, ZWNJ), glyph(m, "A_Hasanta"));

    let mut chars: Vec<char> = out.chars().collect();
    let len = chars.len();
    if len > 0 && chars[len - 1] == HASANTA {
        let ampersand = glyph(m, "A_Hasanta").chars().next().unwrap_or('&');
        if len >= 2 && chars[len - 2] == HASANTA {
            chars[len - 1] = ampersand;
            chars[len - 2] = ampersand;
        } else {
            chars[len - 1] = ampersand;
        }
    }
    out = chars.into_iter().collect();

    out = out.replace(HASANTA, "");
    out = out.replace(ZWJ, "");
    out = out.replace(ZWNJ, "");

    // Every swap below compares two glyphs: a mapping file that has no row for
    // one of them has nothing to swap, and an empty pattern would match at
    // every character boundary.
    let swap = |text: &mut String, left: &str, right: &str| {
        if left.is_empty() || right.is_empty() {
            return;
        }
        *text = text.replace(&joined!(left, right), &joined!(right, left));
    };

    let z_fola = glyph(m, "A_ZFola");
    let reph = glyph(m, "A_Reph");
    swap(&mut out, z_fola, reph);

    for name in [
        "A_UKar1", "A_UKar2", "A_UKar3", "A_UKar4", "A_UUKar1", "A_UUKar2", "A_UUKar3",
    ] {
        swap(&mut out, z_fola, glyph(m, name));
    }

    for (fola, kar) in [
        ("A_RFola_1", "A_UKar1"),
        ("A_RFola_1", "A_UUKar1"),
        ("A_RFola_2", "A_UKar1"),
        ("A_RFola_2", "A_UUKar1"),
    ] {
        swap(&mut out, glyph(m, fola), glyph(m, kar));
    }

    let reph = glyph(m, "A_Reph");
    for kar in ["A_UKar1", "A_UKar2", "A_UKar3", "A_UKar4"] {
        swap(&mut out, reph, glyph(m, kar));
    }
    // A u-kar in front of a reph takes the second form.
    let ukar1 = glyph(m, "A_UKar1");
    let ukar2 = glyph(m, "A_UKar2");
    if !ukar1.is_empty() && !ukar2.is_empty() && !reph.is_empty() {
        out = out.replace(&joined!(ukar1, reph), &joined!(ukar2, reph));
    }

    for kar in ["A_UUKar1", "A_UUKar2", "A_UUKar3"] {
        swap(&mut out, reph, glyph(m, kar));
    }
    let uukar1 = glyph(m, "A_UUKar1");
    let uukar2 = glyph(m, "A_UUKar2");
    if !uukar1.is_empty() && !uukar2.is_empty() && !reph.is_empty() {
        out = out.replace(&joined!(uukar1, reph), &joined!(uukar2, reph));
    }

    // `KarCorrections`: the file's own fixes for a glyph followed by a kar.
    for correction in &m.kar_corrections {
        if correction.char_str.is_empty() || correction.from.is_empty() {
            continue;
        }
        out = out.replace(
            &joined!(correction.char_str, correction.from),
            &joined!(correction.char_str, correction.to),
        );
    }

    // Strict sanitization: no Bengali code point, no zero-width, no BOM.
    out.chars()
        .filter(|c| {
            let code = u32::from(*c);
            !(0x0980..=0x09ff).contains(&code)
                && !(0x200b..=0x200f).contains(&code)
                && code != 0xfeff
        })
        .collect()
}

/// `TUnicodeToBijoy2000.Convert` with the built-in table and no mapping file.
///
/// Stages that a mapping file would turn on — the vowel rules, the r-phala
/// rules and the toggle state — are absent because the shipped default is
/// absent: `VowelRules` and `RfolaRules` start empty.
#[must_use]
pub fn convert(text: &str) -> String {
    convert_with(Mapping::builtin(), text)
}

/// `TUnicodeToBijoy2000.Convert` with a loaded mapping file.
#[must_use]
pub fn convert_with(m: &Mapping, text: &str) -> String {
    convert_stages(m, text, true, &HashMap::new())
}

/// The conversion the layout engines actually perform, not the converter
/// dialog's.
///
/// The Pascal engines construct their converter but never call
/// ResetAnsiToDefaults, so the replacement tables that collapse full forms
/// stay empty. A full form is still assembled from its per-character stages
/// (ক্ becomes K&amp;, then ক্ত becomes K—), but the table that would turn
/// ক্ত into the single glyph ³ never runs. The captured edit streams
/// (oracle/capture/edits.*.11.tsv) are produced in this mode, so the engines
/// must use it; the converter CLI keeps convert.
#[must_use]
pub fn convert_engine(text: &str) -> String {
    convert_engine_with(Mapping::builtin(), text)
}

/// The conversion the layout engines perform, with `m` selected.
///
/// A file fills the full-form tables the way `ResetAnsiToDefaults` does, so the
/// engines then run the full-form stages; the built-in table does not, which is
/// what the built-in captures show (ক্ত is `K—` there and `³` under V1).
#[must_use]
pub fn convert_engine_with(m: &Mapping, text: &str) -> String {
    convert_stages(m, text, m.has_file_tables(), &HashMap::new())
}

/// The shared pipeline. prepared selects the two table-driven full-form
/// stages that only a converter dialog configures.
fn convert_stages(
    m: &Mapping,
    text: &str,
    prepared: bool,
    toggles: &HashMap<String, bool>,
) -> String {
    if text.is_empty() {
        return String::new();
    }
    // `CustomPreReplacements`: the mapping's own first pass, before any stage.
    let prepared_text = apply(text, &m.pre_replacements);
    let mut out = if prepared {
        kar_inclusive_full_forms(m, &prepared_text)
    } else {
        prepared_text
    };
    // Phase A: the `pre` vowel rules run on raw Unicode, before de-normalising.
    out = apply_vowel_pass(m, &out, "pre", toggles);
    out = de_normalize(&out);
    out = replace_numbers(m, &out);
    out = rearrange_kars(&out);
    out = rearrange_reph(m, &out);
    out = apply_vowel_kars(m, &out, toggles);
    if prepared {
        out = replace_full_forms(m, &out);
    }
    out = replace_kars_vowels(m, &out);
    out = engine_conjunct_ligatures(m, &out);
    out = r_fola_z_fola_hasanta(m, &out);
    // The trailing hasanta is held back while the half forms are chosen, so a
    // word that ends in `্` keeps its `&` instead of a half form of the letter
    // before it (`Convert`'s flicker-free protection).
    out = with_trailing_hasanta_held(&out, |text| first_half_forms(m, text));
    out = second_half_forms(m, &out);
    out = consonants(m, &out);
    // Phase B: the `post` vowel rules revisit the glyphs the main pass emitted.
    out = apply_vowel_pass(m, &out, "post", toggles);
    out = final_touch(m, &out);
    // `CustomPostReplacements`: the mapping's own last pass.
    apply(&out, &m.post_replacements)
}

/// `FindMappingToggle`: the best mapping for the consonant part, used by the
/// toggle-state stage. Returns whether that mapping (or the rule) is a
/// backspace-toggle and the matched cluster.
fn find_mapping_toggle(m: &Mapping, rule: &VowelRule, consonant_part: &str) -> (bool, String) {
    let mut map_toggle = rule.toggle_backspace;
    if consonant_part.is_empty() {
        return (map_toggle, String::new());
    }
    // Strip a trailing z-phala.
    let chars: Vec<char> = consonant_part.chars().collect();
    let mut actual = consonant_part.to_string();
    let mut len = chars.len();
    if len >= 2 && chars[len - 1] == '\u{9af}' && chars[len - 2] == '\u{9cd}' {
        actual = chars[..len - 2].iter().collect();
        len -= 2;
    }
    if actual.is_empty() {
        return (map_toggle, String::new());
    }
    let actual_chars: Vec<char> = actual.chars().collect();
    let last_c = actual_chars[len - 1];

    let mut best_len = 0usize;
    let mut best_toggle = rule.toggle_backspace;
    let mut best_cluster = String::new();

    for mapping in &rule.mappings {
        let consonants: Vec<char> = mapping.consonants.chars().collect();
        if consonants.is_empty() {
            continue;
        }
        let mut match_len = 0;
        // Direct match.
        if consonants.len() == 1
            && last_c == consonants[0]
            && !has_hasanta_before(&actual_chars, len)
        {
            match_len = if mapping.match_mode == 1 {
                1
            } else {
                consonants.len()
            };
        } else {
            let found = m.group_match_len(&actual_chars, len - 1, &mapping.consonants);
            if found > 0 {
                match_len = if mapping.match_mode == 1 { 1 } else { found };
            }
        }
        if match_len > best_len {
            best_len = match_len;
            best_toggle = mapping.toggle_backspace;
            best_cluster = actual_chars[len - match_len..len].iter().collect();
        }
    }
    if best_len > 0 {
        map_toggle = best_toggle;
    } else {
        // no match: keep rule-level toggle but no cluster
        best_cluster.clear();
    }
    (map_toggle, best_cluster)
}

fn count_occurrences(needle: &str, haystack: &str) -> usize {
    if needle.is_empty() || haystack.is_empty() {
        return 0;
    }
    let mut count = 0;
    let mut pos = 0;
    while let Some(idx) = haystack[pos..].find(needle) {
        count += 1;
        pos += idx + needle.len();
    }
    count
}

/// Stateful converter mirroring `TUnicodeToBijoy2000`: keeps `fLastUniText`
/// and `fToggleStates` across calls so a backspace toggle flips the kar form.
#[derive(Debug, Clone)]
pub struct Converter {
    mapping: Mapping,
    last_uni_text: String,
    toggle_states: HashMap<String, bool>,
}

impl Converter {
    /// Wraps `m` with empty toggle state.
    pub fn new(m: Mapping) -> Self {
        Self {
            mapping: m,
            last_uni_text: String::new(),
            toggle_states: HashMap::new(),
        }
    }

    /// The wrapped mapping.
    pub fn mapping(&self) -> &Mapping {
        &self.mapping
    }

    /// Clears the toggle state and the remembered text.
    pub fn reset(&mut self) {
        self.last_uni_text.clear();
        self.toggle_states.clear();
    }

    /// Converts `text` to ANSI, updating the toggle state.
    pub fn convert(&mut self, text: &str) -> String {
        if text.is_empty() {
            self.toggle_states.clear();
            self.last_uni_text.clear();
            return String::new();
        }
        if text.contains(' ') {
            self.toggle_states.clear();
        }
        if !self.last_uni_text.is_empty() {
            for rule in &self.mapping.vowel_rules {
                if !rule.toggle_backspace && !rule.mappings.iter().any(|m| m.toggle_backspace) {
                    continue;
                }
                let kar_str = rule.kar.clone();
                let consonant_part = text.to_string();
                if self.last_uni_text.chars().count()
                    == text.chars().count() + rule.kar.chars().count()
                    && self.last_uni_text.starts_with(&consonant_part)
                    && self.last_uni_text[consonant_part.len()..] == kar_str
                {
                    let (map_toggle, matched_cluster) =
                        find_mapping_toggle(&self.mapping, rule, &consonant_part);
                    if map_toggle {
                        let occ = count_occurrences(&rule.kar, &self.last_uni_text);
                        let key = format!("{}|{}|{}", matched_cluster, rule.kar, occ);
                        let current = self.toggle_states.get(&key).copied().unwrap_or(false);
                        self.toggle_states.insert(key, !current);
                    }
                }
            }
        }
        self.last_uni_text = text.to_string();
        convert_stages(
            &self.mapping,
            text,
            self.mapping.has_file_tables(),
            &self.toggle_states,
        )
    }
}

impl Default for Converter {
    fn default() -> Self {
        Self::new(Mapping::builtin().clone())
    }
}
