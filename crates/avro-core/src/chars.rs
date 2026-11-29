//! The Bengali character table and the predicates that go with it.
//!
//! Ported from `BanglaChars.pas` of the same project (MPL-2.0), work package
//! 1.1. Every constant keeps its Pascal identifier in its documentation so a
//! reviewer can diff this file against the Delphi unit line by line.
//!
//! The Pascal unit declares its constants as `Char = #$98C` and its predicates
//! take a `string` and look at `S[1]`. Here the constants are `char` and the
//! single-character predicates take a `char`, because a caller that already has
//! a character should not have to build a string to ask about it.
//! [`is_modifier_or_joiner`] keeps the string parameter: it is defined by the
//! *length* of its argument, and that is behaviour, not convenience.
//!
//! Nothing here reads or writes anything, and nothing here is platform
//! specific: this is a table and four questions about it.

/// Bengali vocalic L (`ঌ`). Pascal: `b_Vocalic_L`.
pub const B_VOCALIC_L: char = '\u{098C}';
/// Bengali vocalic LL (`ৡ`). Pascal: `b_Vocalic_LL`.
pub const B_VOCALIC_LL: char = '\u{09E1}';
/// Bengali vocalic RR (`ঋ` in the Vedic range). Pascal: `b_Vocalic_RR`.
pub const B_VOCALIC_RR: char = '\u{09E0}';

/// Vocalic RR kar (`ৄ`). Pascal: `b_Vocalic_RR_Kar`.
pub const B_VOCALIC_RR_KAR: char = '\u{09C4}';
/// Vocalic L kar (`ৢ`). Pascal: `b_Vocalic_L_Kar`.
pub const B_VOCALIC_L_KAR: char = '\u{09E2}';
/// Vocalic LL kar (`ৣ`). Pascal: `b_Vocalic_LL_Kar`.
pub const B_VOCALIC_LL_KAR: char = '\u{09E3}';

/// Nukta (`়`). Pascal: `b_Nukta`.
pub const B_NUKTA: char = '\u{09BC}';
/// Avagraha (`ঽ`). Pascal: `b_Avagraha`.
pub const B_AVAGRAHA: char = '\u{09BD}';
/// Length mark (`ৗ`). Pascal: `b_LengthMark`.
pub const B_LENGTH_MARK: char = '\u{09D7}';

/// Rupee mark (`৲`). Pascal: `b_RupeeMark`.
pub const B_RUPEE_MARK: char = '\u{09F2}';
/// Currency numerator one (`৴`). Pascal: `b_CurrencyNumerator1`.
pub const B_CURRENCY_NUMERATOR_1: char = '\u{09F4}';
/// Currency numerator two (`৵`). Pascal: `b_CurrencyNumerator2`.
pub const B_CURRENCY_NUMERATOR_2: char = '\u{09F5}';
/// Currency numerator three (`৶`). Pascal: `b_CurrencyNumerator3`.
pub const B_CURRENCY_NUMERATOR_3: char = '\u{09F6}';
/// Currency numerator four (`৷`). Pascal: `b_CurrencyNumerator4`.
pub const B_CURRENCY_NUMERATOR_4: char = '\u{09F7}';
/// Currency numerator one less than denominator (`৸`).
/// Pascal: `b_CurrencyNumerator1LessThanDenominator`.
pub const B_CURRENCY_NUMERATOR_1_LESS_THAN_DENOMINATOR: char = '\u{09F8}';
/// Currency denominator sixteen (`৹`). Pascal: `b_CurrencyDenominator16`.
pub const B_CURRENCY_DENOMINATOR_16: char = '\u{09F9}';
/// Currency esshar (`৺`). Pascal: `b_CurrencyEsshar`.
pub const B_CURRENCY_ESSHAR: char = '\u{09FA}';

/// Bengali zero (`০`). Pascal: `b_0`.
pub const B_0: char = '\u{09E6}';
/// Bengali one (`১`). Pascal: `b_1`.
pub const B_1: char = '\u{09E7}';
/// Bengali two (`২`). Pascal: `b_2`.
pub const B_2: char = '\u{09E8}';
/// Bengali three (`৩`). Pascal: `b_3`.
pub const B_3: char = '\u{09E9}';
/// Bengali four (`৪`). Pascal: `b_4`.
pub const B_4: char = '\u{09EA}';
/// Bengali five (`৫`). Pascal: `b_5`.
pub const B_5: char = '\u{09EB}';
/// Bengali six (`৬`). Pascal: `b_6`.
pub const B_6: char = '\u{09EC}';
/// Bengali seven (`৭`). Pascal: `b_7`.
pub const B_7: char = '\u{09ED}';
/// Bengali eight (`৮`). Pascal: `b_8`.
pub const B_8: char = '\u{09EE}';
/// Bengali nine (`৯`). Pascal: `b_9`.
pub const B_9: char = '\u{09EF}';

/// Vowel A (`অ`). Pascal: `b_A`.
pub const B_A: char = '\u{0985}';
/// Vowel AA (`আ`). Pascal: `b_AA`.
pub const B_AA: char = '\u{0986}';
/// Kar AA (`া`). Pascal: `b_AAkar`.
pub const B_AAKAR: char = '\u{09BE}';
/// Vowel I (`ই`). Pascal: `b_I`.
pub const B_I: char = '\u{0987}';
/// Vowel II (`ঈ`). Pascal: `b_II`.
pub const B_II: char = '\u{0988}';
/// Kar II (`ী`). Pascal: `b_IIkar`.
pub const B_IIKAR: char = '\u{09C0}';
/// Kar I (`ি`). Pascal: `b_Ikar`.
pub const B_IKAR: char = '\u{09BF}';
/// Vowel U (`উ`). Pascal: `b_U`.
pub const B_U: char = '\u{0989}';
/// Kar U (`ু`). Pascal: `b_Ukar`.
pub const B_UKAR: char = '\u{09C1}';
/// Vowel UU (`ঊ`). Pascal: `b_UU`.
pub const B_UU: char = '\u{098A}';
/// Kar UU (`ূ`). Pascal: `b_UUkar`.
pub const B_UUKAR: char = '\u{09C2}';
/// Vowel RRI (`ঋ`). Pascal: `b_RRI`.
pub const B_RRI: char = '\u{098B}';
/// Kar RRI (`ৃ`). Pascal: `b_RRIkar`.
pub const B_RRIKAR: char = '\u{09C3}';
/// Vowel E (`এ`). Pascal: `b_E`.
pub const B_E: char = '\u{098F}';
/// Kar E (`ে`). Pascal: `b_Ekar`.
pub const B_EKAR: char = '\u{09C7}';
/// Vowel O (`ও`). Pascal: `b_O`.
pub const B_O: char = '\u{0993}';
/// Vowel OI (`ঐ`). Pascal: `b_OI`.
pub const B_OI: char = '\u{0990}';
/// Kar OI (`ৈ`). Pascal: `b_OIkar`.
pub const B_OIKAR: char = '\u{09C8}';
/// Kar O (`ো`). Pascal: `b_Okar`.
pub const B_OKAR: char = '\u{09CB}';
/// Vowel OU (`ঔ`). Pascal: `b_OU`.
pub const B_OU: char = '\u{0994}';
/// Kar OU (`ৌ`). Pascal: `b_OUkar`.
pub const B_OUKAR: char = '\u{09CC}';

/// Anushar (`ং`). Pascal: `b_Anushar` (sic).
pub const B_ANUSHAR: char = '\u{0982}';
/// Consonant B (`ব`). Pascal: `b_B`.
pub const B_B: char = '\u{09AC}';
/// Consonant BH (`ভ`). Pascal: `b_Bh`.
pub const B_BH: char = '\u{09AD}';
/// Bisharga (`ঃ`). Pascal: `b_Bisharga`.
pub const B_BISHARGA: char = '\u{0983}';
/// Consonant C (`চ`). Pascal: `b_C`.
pub const B_C: char = '\u{099A}';
/// Consonant CH (`ছ`). Pascal: `b_CH`.
pub const B_CH: char = '\u{099B}';
/// Chandrabindu (`ঁ`). Pascal: `b_Chandra`.
pub const B_CHANDRA: char = '\u{0981}';
/// Consonant D (`দ`). Pascal: `b_D`.
pub const B_D: char = '\u{09A6}';
/// Consonant DD (`ড`). Pascal: `b_Dd`.
pub const B_DD: char = '\u{09A1}';
/// Consonant DDH (`ঢ`). Pascal: `b_Ddh`.
pub const B_DDH: char = '\u{09A2}';
/// Consonant DH (`ধ`). Pascal: `b_Dh`.
pub const B_DH: char = '\u{09A7}';
/// Consonant G (`গ`). Pascal: `b_G`.
pub const B_G: char = '\u{0997}';
/// Consonant GH (`ঘ`). Pascal: `b_GH`.
pub const B_GH: char = '\u{0998}';
/// Consonant H (`হ`). Pascal: `b_H`.
pub const B_H: char = '\u{09B9}';
/// Consonant J (`জ`). Pascal: `b_J`.
pub const B_J: char = '\u{099C}';
/// Consonant JH (`ঝ`). Pascal: `b_JH`.
pub const B_JH: char = '\u{099D}';
/// Consonant K (`ক`). Pascal: `b_K`.
pub const B_K: char = '\u{0995}';
/// Consonant KH (`খ`). Pascal: `b_KH`.
pub const B_KH: char = '\u{0996}';
/// Consonant L (`ল`). Pascal: `b_L`.
pub const B_L: char = '\u{09B2}';
/// Consonant M (`ম`). Pascal: `b_M`.
pub const B_M: char = '\u{09AE}';
/// Consonant N (`ন`). Pascal: `b_N`.
pub const B_N: char = '\u{09A8}';
/// Consonant NGA (`ঙ`). Pascal: `b_NGA`.
pub const B_NGA: char = '\u{0999}';
/// Consonant NN (`ণ`). Pascal: `b_Nn`.
pub const B_NN: char = '\u{09A3}';
/// Consonant NYA (`ঞ`). Pascal: `b_NYA`.
pub const B_NYA: char = '\u{099E}';
/// Consonant P (`প`). Pascal: `b_P`.
pub const B_P: char = '\u{09AA}';
/// Consonant PH (`ফ`). Pascal: `b_Ph`.
pub const B_PH: char = '\u{09AB}';
/// Consonant R (`র`). Pascal: `b_R`.
pub const B_R: char = '\u{09B0}';
/// Consonant RR (`ড়`). Pascal: `b_Rr`.
pub const B_RR: char = '\u{09DC}';
/// Consonant RRH (`ঢ়`). Pascal: `b_Rrh`.
pub const B_RRH: char = '\u{09DD}';
/// Consonant S (`স`). Pascal: `b_S`.
pub const B_S: char = '\u{09B8}';
/// Consonant SH (`শ`). Pascal: `b_Sh`.
pub const B_SH: char = '\u{09B6}';
/// Consonant SS (`ষ`). Pascal: `b_Ss`.
pub const B_SS: char = '\u{09B7}';
/// Consonant T (`ত`). Pascal: `b_T`.
pub const B_T: char = '\u{09A4}';
/// Consonant TH (`থ`). Pascal: `b_Th`.
pub const B_TH: char = '\u{09A5}';
/// Consonant TT (`ট`). Pascal: `b_Tt`.
pub const B_TT: char = '\u{099F}';
/// Consonant TTH (`ঠ`). Pascal: `b_Tth`.
pub const B_TTH: char = '\u{09A0}';
/// Consonant Y (`য়`). Pascal: `b_Y`.
pub const B_Y: char = '\u{09DF}';
/// Consonant Z (`য`). Pascal: `b_Z`.
pub const B_Z: char = '\u{09AF}';
/// Assamese RA (`ৰ`). Pascal: `AssamRa`.
pub const ASSAM_RA: char = '\u{09F0}';
/// Assamese VA (`ৱ`). Pascal: `AssamVa`.
pub const ASSAM_VA: char = '\u{09F1}';
/// Khanda-ta (`ৎ`). Pascal: `b_Khandatta`.
pub const B_KHANDATTA: char = '\u{09CE}';

/// Dari, the Bengali full stop (`।`). Pascal: `b_Dari`.
pub const B_DARI: char = '\u{0964}';
/// Hasanta, the virama joiner (`্`). Pascal: `b_Hasanta`.
pub const B_HASANTA: char = '\u{09CD}';
/// Taka sign (`৳`). Pascal: `b_Taka`.
pub const B_TAKA: char = '\u{09F3}';
/// Zero-width joiner. Pascal: `ZWJ`.
pub const ZWJ: char = '\u{200D}';
/// Zero-width non-joiner. Pascal: `ZWNJ`.
pub const ZWNJ: char = '\u{200C}';
/// Left single quotation mark (`‘`). Pascal: `b_StartSingleQuote`.
pub const B_START_SINGLE_QUOTE: char = '\u{2018}';
/// Right single quotation mark (`’`). Pascal: `b_EndSingleQuote`.
pub const B_END_SINGLE_QUOTE: char = '\u{2019}';
/// Left double quotation mark (`“`). Pascal: `b_StartDoubleQuote`.
pub const B_START_DOUBLE_QUOTE: char = '\u{201C}';
/// Right double quotation mark (`”`). Pascal: `b_EndDoubleQuote`.
pub const B_END_DOUBLE_QUOTE: char = '\u{201D}';

/// Whether `c` is a Bengali vowel **or** a vowel sign.
///
/// The Pascal predicate is named `IsVowel` and answers for both `অ` and `া`,
/// which surprises a caller expecting "an independent vowel"; the name is kept
/// so that a port bug cannot hide behind a rename.
#[must_use]
pub fn is_vowel(c: char) -> bool {
    matches!(
        c,
        B_A | B_AA
            | B_AAKAR
            | B_I
            | B_II
            | B_IIKAR
            | B_IKAR
            | B_U
            | B_UKAR
            | B_UU
            | B_UUKAR
            | B_RRI
            | B_RRIKAR
            | B_E
            | B_EKAR
            | B_OI
            | B_OIKAR
            | B_O
            | B_OKAR
            | B_OU
            | B_OUKAR
            | B_VOCALIC_L
            | B_VOCALIC_LL
            | B_VOCALIC_RR
            | B_VOCALIC_RR_KAR
            | B_VOCALIC_L_KAR
            | B_VOCALIC_LL_KAR
    )
}

/// Whether `c` is a bare consonant, with no kar, hasanta or modifier attached.
///
/// Pascal: `IsPureConsonent` (the spelling in the source is `Consonent`).
#[must_use]
pub fn is_pure_consonant(c: char) -> bool {
    matches!(
        c,
        B_B | B_BH
            | B_C
            | B_CH
            | B_D
            | B_DD
            | B_DDH
            | B_DH
            | B_G
            | B_GH
            | B_H
            | B_J
            | B_JH
            | B_K
            | B_KH
            | B_L
            | B_M
            | B_N
            | B_NGA
            | B_NN
            | B_NYA
            | B_P
            | B_PH
            | B_R
            | B_RR
            | B_RRH
            | B_S
            | B_SH
            | B_SS
            | B_T
            | B_TH
            | B_TT
            | B_TTH
            | B_Z
            | B_Y
            | B_KHANDATTA
            | ASSAM_RA
            | ASSAM_VA
    )
}

/// Whether `c` is a vowel sign (kar), including the vocalic kars.
///
/// Pascal: `IsKar`.
#[must_use]
pub fn is_kar(c: char) -> bool {
    matches!(
        c,
        B_AAKAR
            | B_IIKAR
            | B_IKAR
            | B_UKAR
            | B_UUKAR
            | B_RRIKAR
            | B_EKAR
            | B_OIKAR
            | B_OKAR
            | B_OUKAR
            | B_VOCALIC_RR_KAR
            | B_VOCALIC_L_KAR
            | B_VOCALIC_LL_KAR
    )
}

/// Whether `s` is a modifier or a joiner at the end of a syllable.
///
/// Pascal: `IsModifierOrJoiner`. The three accepted shapes are:
///
/// * one unit — any kar, or the bare hasanta;
/// * two units — ra-phala (`্র`) or ja-phala (`্য`), or the reph (`র্`);
/// * anything else — no.
///
/// The Pascal unit counts UTF-16 code units and indexes `S[1]`/`S[2]`. Every
/// character it names is in the BMP, so counting `char`s here is the same
/// question for the same inputs; a string outside the BMP is answered `false`
/// rather than by a byte-wise accident.
#[must_use]
pub fn is_modifier_or_joiner(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    match chars.next() {
        None => is_kar(first) || first == B_HASANTA,
        Some(second) => {
            chars.next().is_none()
                && ((first == B_HASANTA && (second == B_R || second == B_Z))
                    || (first == B_R && second == B_HASANTA))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every constant in this module with the code point the Delphi unit
    /// declares and the Pascal identifier it had.
    const TABLE: &[(char, u32, &str)] = &[
        (B_VOCALIC_L, 0x098C, "b_Vocalic_L"),
        (B_VOCALIC_LL, 0x09E1, "b_Vocalic_LL"),
        (B_VOCALIC_RR, 0x09E0, "b_Vocalic_RR"),
        (B_VOCALIC_RR_KAR, 0x09C4, "b_Vocalic_RR_Kar"),
        (B_VOCALIC_L_KAR, 0x09E2, "b_Vocalic_L_Kar"),
        (B_VOCALIC_LL_KAR, 0x09E3, "b_Vocalic_LL_Kar"),
        (B_NUKTA, 0x09BC, "b_Nukta"),
        (B_AVAGRAHA, 0x09BD, "b_Avagraha"),
        (B_LENGTH_MARK, 0x09D7, "b_LengthMark"),
        (B_RUPEE_MARK, 0x09F2, "b_RupeeMark"),
        (B_CURRENCY_NUMERATOR_1, 0x09F4, "b_CurrencyNumerator1"),
        (B_CURRENCY_NUMERATOR_2, 0x09F5, "b_CurrencyNumerator2"),
        (B_CURRENCY_NUMERATOR_3, 0x09F6, "b_CurrencyNumerator3"),
        (B_CURRENCY_NUMERATOR_4, 0x09F7, "b_CurrencyNumerator4"),
        (
            B_CURRENCY_NUMERATOR_1_LESS_THAN_DENOMINATOR,
            0x09F8,
            "b_CurrencyNumerator1LessThanDenominator",
        ),
        (B_CURRENCY_DENOMINATOR_16, 0x09F9, "b_CurrencyDenominator16"),
        (B_CURRENCY_ESSHAR, 0x09FA, "b_CurrencyEsshar"),
        (B_0, 0x09E6, "b_0"),
        (B_1, 0x09E7, "b_1"),
        (B_2, 0x09E8, "b_2"),
        (B_3, 0x09E9, "b_3"),
        (B_4, 0x09EA, "b_4"),
        (B_5, 0x09EB, "b_5"),
        (B_6, 0x09EC, "b_6"),
        (B_7, 0x09ED, "b_7"),
        (B_8, 0x09EE, "b_8"),
        (B_9, 0x09EF, "b_9"),
        (B_A, 0x0985, "b_A"),
        (B_AA, 0x0986, "b_AA"),
        (B_AAKAR, 0x09BE, "b_AAkar"),
        (B_I, 0x0987, "b_I"),
        (B_II, 0x0988, "b_II"),
        (B_IIKAR, 0x09C0, "b_IIkar"),
        (B_IKAR, 0x09BF, "b_Ikar"),
        (B_U, 0x0989, "b_U"),
        (B_UKAR, 0x09C1, "b_Ukar"),
        (B_UU, 0x098A, "b_UU"),
        (B_UUKAR, 0x09C2, "b_UUkar"),
        (B_RRI, 0x098B, "b_RRI"),
        (B_RRIKAR, 0x09C3, "b_RRIkar"),
        (B_E, 0x098F, "b_E"),
        (B_EKAR, 0x09C7, "b_Ekar"),
        (B_O, 0x0993, "b_O"),
        (B_OI, 0x0990, "b_OI"),
        (B_OIKAR, 0x09C8, "b_OIkar"),
        (B_OKAR, 0x09CB, "b_Okar"),
        (B_OU, 0x0994, "b_OU"),
        (B_OUKAR, 0x09CC, "b_OUkar"),
        (B_ANUSHAR, 0x0982, "b_Anushar"),
        (B_B, 0x09AC, "b_B"),
        (B_BH, 0x09AD, "b_Bh"),
        (B_BISHARGA, 0x0983, "b_Bisharga"),
        (B_C, 0x099A, "b_C"),
        (B_CH, 0x099B, "b_CH"),
        (B_CHANDRA, 0x0981, "b_Chandra"),
        (B_D, 0x09A6, "b_D"),
        (B_DD, 0x09A1, "b_Dd"),
        (B_DDH, 0x09A2, "b_Ddh"),
        (B_DH, 0x09A7, "b_Dh"),
        (B_G, 0x0997, "b_G"),
        (B_GH, 0x0998, "b_GH"),
        (B_H, 0x09B9, "b_H"),
        (B_J, 0x099C, "b_J"),
        (B_JH, 0x099D, "b_JH"),
        (B_K, 0x0995, "b_K"),
        (B_KH, 0x0996, "b_KH"),
        (B_L, 0x09B2, "b_L"),
        (B_M, 0x09AE, "b_M"),
        (B_N, 0x09A8, "b_N"),
        (B_NGA, 0x0999, "b_NGA"),
        (B_NN, 0x09A3, "b_Nn"),
        (B_NYA, 0x099E, "b_NYA"),
        (B_P, 0x09AA, "b_P"),
        (B_PH, 0x09AB, "b_Ph"),
        (B_R, 0x09B0, "b_R"),
        (B_RR, 0x09DC, "b_Rr"),
        (B_RRH, 0x09DD, "b_Rrh"),
        (B_S, 0x09B8, "b_S"),
        (B_SH, 0x09B6, "b_Sh"),
        (B_SS, 0x09B7, "b_Ss"),
        (B_T, 0x09A4, "b_T"),
        (B_TH, 0x09A5, "b_Th"),
        (B_TT, 0x099F, "b_Tt"),
        (B_TTH, 0x09A0, "b_Tth"),
        (B_Y, 0x09DF, "b_Y"),
        (B_Z, 0x09AF, "b_Z"),
        (ASSAM_RA, 0x09F0, "AssamRa"),
        (ASSAM_VA, 0x09F1, "AssamVa"),
        (B_KHANDATTA, 0x09CE, "b_Khandatta"),
        (B_DARI, 0x0964, "b_Dari"),
        (B_HASANTA, 0x09CD, "b_Hasanta"),
        (B_TAKA, 0x09F3, "b_Taka"),
        (ZWJ, 0x200D, "ZWJ"),
        (ZWNJ, 0x200C, "ZWNJ"),
        (B_START_SINGLE_QUOTE, 0x2018, "b_StartSingleQuote"),
        (B_END_SINGLE_QUOTE, 0x2019, "b_EndSingleQuote"),
        (B_START_DOUBLE_QUOTE, 0x201C, "b_StartDoubleQuote"),
        (B_END_DOUBLE_QUOTE, 0x201D, "b_EndDoubleQuote"),
    ];

    #[test]
    fn every_constant_has_the_code_point_the_delphi_unit_declares() {
        for (character, code_point, pascal_name) in TABLE {
            assert_eq!(
                *character as u32, *code_point,
                "{pascal_name} should be U+{code_point:04X}",
            );
        }
    }

    #[test]
    fn the_table_covers_ninety_eight_distinct_characters() {
        assert_eq!(TABLE.len(), 98);

        let mut seen = std::collections::BTreeSet::new();
        for (character, _, pascal_name) in TABLE {
            assert!(
                seen.insert(*character),
                "{pascal_name} duplicates another constant",
            );
        }
    }

    #[test]
    fn a_vowel_is_a_vowel_or_a_kar() {
        // Independent vowels.
        for vowel in [B_A, B_AA, B_I, B_II, B_U, B_UU, B_RRI, B_E, B_O, B_OI, B_OU] {
            assert!(is_vowel(vowel), "{vowel:?} is an independent vowel");
        }
        // Kar forms, which the Pascal predicate also calls a vowel.
        for kar in [B_AAKAR, B_IKAR, B_IIKAR, B_UKAR, B_UUKAR, B_RRIKAR, B_EKAR] {
            assert!(is_vowel(kar), "{kar:?} is a vowel sign");
        }
        for not_vowel in [B_K, B_HASANTA, B_0, B_DARI, B_CHANDRA, 'a', ZWJ] {
            assert!(!is_vowel(not_vowel), "{not_vowel:?} is not a vowel");
        }
    }

    #[test]
    fn a_pure_consonant_has_no_kar_or_modifier() {
        for consonant in [B_K, B_KH, B_G, B_T, B_TT, B_NGA, B_NYA, B_Z, B_Y] {
            assert!(is_pure_consonant(consonant), "{consonant:?} is a consonant");
        }
        assert!(is_pure_consonant(ASSAM_RA));
        assert!(is_pure_consonant(ASSAM_VA));
        assert!(is_pure_consonant(B_KHANDATTA));
        for not_consonant in [
            B_AAKAR, B_EKAR, B_HASANTA, B_ANUSHAR, B_BISHARGA, B_CHANDRA, B_0,
        ] {
            assert!(
                !is_pure_consonant(not_consonant),
                "{not_consonant:?} is not a bare consonant",
            );
        }
    }

    #[test]
    fn a_kar_is_a_vowel_sign_and_not_its_independent_vowel() {
        for kar in [
            B_AAKAR, B_IKAR, B_IIKAR, B_UKAR, B_UUKAR, B_RRIKAR, B_EKAR, B_OIKAR,
        ] {
            assert!(is_kar(kar), "{kar:?} is a kar");
        }
        assert!(is_kar(B_OKAR));
        assert!(is_kar(B_OUKAR));

        // The pairs a port is most likely to confuse.
        assert!(!is_kar(B_AA), "`আ` is the vowel, not the kar");
        assert!(!is_kar(B_I), "`ই` is the vowel, not the kar");
        assert!(!is_kar(B_E), "`এ` is the vowel, not the kar");
        assert!(!is_kar(B_K));
        assert!(!is_kar(B_HASANTA));
    }

    #[test]
    fn a_modifier_or_joiner_is_defined_by_its_length() {
        assert!(
            !is_modifier_or_joiner(""),
            "the empty string is not a modifier"
        );
        assert!(is_modifier_or_joiner("\u{09BF}"), "`ি` is a kar");
        assert!(is_modifier_or_joiner("\u{09CD}"), "`্` is the bare hasanta");
        assert!(is_modifier_or_joiner("\u{09CD}\u{09B0}"), "ra-phala `্র`");
        assert!(is_modifier_or_joiner("\u{09CD}\u{09AF}"), "ja-phala `্য`");
        assert!(is_modifier_or_joiner("\u{09B0}\u{09CD}"), "reph `র্`");
        assert!(!is_modifier_or_joiner("\u{0995}"), "`ক` is a consonant");
        assert!(
            !is_modifier_or_joiner("\u{0995}\u{09CD}"),
            "hasanta after a consonant"
        );
        assert!(
            !is_modifier_or_joiner("\u{09CD}\u{0995}"),
            "`্` + `ক` is a conjunct start"
        );
        assert!(
            !is_modifier_or_joiner("\u{0995}\u{09CD}\u{09B7}"),
            "three units"
        );
    }

    #[test]
    fn a_string_outside_the_bmp_is_not_a_modifier() {
        assert!(!is_modifier_or_joiner("😀"));
        assert!(!is_modifier_or_joiner("\u{09BF}😀"));
    }
}
