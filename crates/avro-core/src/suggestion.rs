//! The candidate list a phonetic shell shows above its caret.
//!
//! The engine's contract is one [`Edit`](crate::Edit) per key; a candidate
//! window needs a list, and that list is what this module builds from the keys
//! typed since the word began (`docs/DECISIONS.md` R-D26).
//!
//! The model is `riti`'s (OpenBangla, MPL-2.0), the library behind Bongo's
//! keyboard: a candidate is an autocorrect entry, a dictionary word the typed
//! prefix can spell, an emoji the keys or that word stand for, the plain
//! transliteration of the prefix, or the literal English text, in that order.
//! Dictionary words are ranked by how far they sit from the transliteration,
//! so `bhal` puts `ভাল` above `বহাল`.
//!
//! Two rows are pinned in front of that ranking (R-D39). The very first
//! candidate is always the transliteration, because that is the word the
//! composition under the caret already shows: a popup that highlighted anything
//! else would invite the user to commit a word they are not looking at. The
//! autocorrect entry comes next, and the word the user picked for these keys
//! after that. Neither is ever pre-selected; a shell's Space commits the first
//! row unless the user moved the highlight themselves.
//!
//! The emoji tables are `emojicon`'s, the crate `riti` already uses (R-D27):
//! the whole typed term as an emoticon (`:)`), otherwise the roman word as a
//! GitHub shortcode (`smile`), otherwise the Bengali names of the dictionary
//! words the keys already offered.
//!
//! A word that ends in one of `riti`'s roman endings (`kothagulo`) also gets
//! the dictionary's base words with the Bengali ending attached (`কথাগুলো`),
//! joined by the same rules the Delphi engine uses (R-D28).
//!
//! What is *not* here: the abbreviation table and the learned candidate
//! dictionary. Learning is a shell concern (it writes a file, and this crate
//! may not do I/O).

use std::collections::BTreeMap;

use crate::learned::LearnedWords;

/// The hard ceiling on a candidate list.
///
/// Forty fills several pages of the candidate card (six rows a page), so the
/// user can page through suggestions without letting the list (and therefore
/// the candidate strings) grow unboundedly with the dictionary.
pub const MAX_CANDIDATES: usize = 40;

/// Where a candidate came from. The variants are ordered, and that order is
/// the order a candidate window shows them in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// A word from the user's autocorrect table (`ami` → `আমি`).
    AutoCorrect,
    /// A word from the shipped dictionary that the prefix can spell.
    Dictionary,
    /// An emoji the typed text or one of its dictionary words stands for.
    Emoji,
    /// The plain transliteration of the prefix (`rupantor`'s answer).
    Phonetic,
    /// The literal ASCII keys, for when the user meant English.
    English,
}

/// One entry in the candidate list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    text: String,
    origin: Origin,
    /// Lower sorts first inside an [`Origin`]. For [`Origin::Dictionary`] it
    /// is the edit distance to the transliteration, which is what makes `ভালো`
    /// beat `ভাল` for `bhalo`.
    rank: u16,
    /// How many times the user has committed this word for these keys.
    ///
    /// It sorts **before** [`rank`](Self::rank) inside an origin, so a word the
    /// user has chosen comes back above a word the dictionary merely ranks
    /// closer (R-D44). Zero for a word nobody has chosen.
    learned: u32,
    /// The position the candidate was added in. It breaks a rank tie, so the
    /// dictionary's own order (common words first) survives: `kotha` keeps
    /// `কথা` above `কটা` although both sit one edit from the transliteration.
    order: usize,
}

impl Candidate {
    fn new(text: String, origin: Origin, rank: u16, order: usize) -> Self {
        Self {
            text,
            origin,
            rank,
            learned: 0,
            order,
        }
    }

    /// The text to insert if this candidate is chosen.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Where the candidate came from.
    #[must_use]
    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// How many times the user has committed this word for these keys.
    #[must_use]
    pub fn learned(&self) -> u32 {
        self.learned
    }
}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.origin
            .cmp(&other.origin)
            // More often chosen sorts first, so a learned word beats a word
            // the distance ranking likes better.
            .then(other.learned.cmp(&self.learned))
            .then(self.rank.cmp(&other.rank))
            .then(self.order.cmp(&other.order))
            .then_with(|| self.text.cmp(&other.text))
    }
}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// How a candidate list is built.
#[derive(Debug, Clone)]
pub struct SuggestionOptions<'a> {
    /// Offer the raw typed keys as the second candidate, so a phonetic user who
    /// meant English can pick exactly what they typed: one `Down`, `2`, a click
    /// or a wheel notch reaches it.
    ///
    /// A shell asks for this in phonetic mode only. `Session::suggestion`
    /// answers `None` for a fixed layout, so a Probhat, Jatiya, Avro Easy or
    /// Bornona session never offers ASCII at all (R-D40).
    pub include_english: bool,
    /// Offer emoji (§ R-D27). Bongo's window shows them; an ANSI-mode shell
    /// draws no window at all, so this costs it nothing.
    pub include_emoji: bool,
    /// Offer words from the shipped dictionary (and its suffix expansion).
    /// Off in the character-only and classic phonetic modes.
    pub include_dictionary: bool,
    /// Retained for the C ABI (`avro-ffi`); the transliteration is always the
    /// first row now, so this changes nothing (R-D39).
    pub phonetic_first: bool,
    /// How many candidates to keep. Zero is treated as one.
    pub limit: usize,
    /// The shell's autocorrect table: ASCII keys to the Bengali word.
    pub autocorrect: Option<&'a BTreeMap<String, String>>,
    /// What the user picked the last time this prefix was typed, so their
    /// choice survives the next keystroke.
    pub picks: Option<&'a BTreeMap<String, String>>,
    /// The words the user has committed for prefixes, so a chosen word ranks
    /// above one nobody has chosen (R-D44).
    ///
    /// A shell puts the store it loaded here; `Session::suggestion` fills it in
    /// from the store the session owns, so a caller that holds no store (the C
    /// ABI's first version) still gets the plain ranking.
    pub learned: Option<&'a LearnedWords>,
}

impl Default for SuggestionOptions<'_> {
    fn default() -> Self {
        Self {
            include_english: false,
            include_emoji: true,
            include_dictionary: true,
            phonetic_first: false,
            limit: 10,
            autocorrect: None,
            picks: None,
            learned: None,
        }
    }
}

/// The list a candidate window shows, with one entry selected.
///
/// The first candidate is always the word the composition already shows, so a
/// shell that highlights [`selected`](Self::selected) never disagrees with the
/// text under the caret. The highlight starts there and only a shell's user
/// moves it (R-D39).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    phonetic: String,
    candidates: Vec<Candidate>,
    selected: usize,
}

impl Suggestion {
    /// The plain transliteration the list was built around.
    ///
    /// It is also in [`candidates`](Self::candidates) unless a dictionary word
    /// spells it exactly, in which case the dictionary entry is the only copy.
    #[must_use]
    pub fn phonetic(&self) -> &str {
        &self.phonetic
    }

    /// The candidates, best first.
    #[must_use]
    pub fn candidates(&self) -> &[Candidate] {
        &self.candidates
    }

    /// The candidate texts, best first.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.candidates.iter().map(Candidate::text)
    }

    /// How many candidates there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.candidates.len()
    }

    /// True when the list is empty, which happens only for an empty buffer.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.candidates.is_empty()
    }

    /// The index of the selected candidate.
    #[must_use]
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// The selected candidate's text, if there is one.
    #[must_use]
    pub fn selected_text(&self) -> Option<&str> {
        self.candidates.get(self.selected).map(Candidate::text)
    }

    /// Moves the selection, clamped to the list.
    pub fn select(&mut self, index: usize) {
        if !self.candidates.is_empty() {
            self.selected = index.min(self.candidates.len() - 1);
        }
    }
}

/// Builds the candidate list for `keys`, the ASCII typed since the word began.
///
/// ```
/// let list = avro_core::suggestion::suggest("bhalo", &Default::default());
/// assert!(list.texts().any(|text| text == "ভাল"));
/// assert_eq!(list.phonetic(), "ভাল");
/// ```
#[must_use]
pub fn suggest(keys: &str, options: &SuggestionOptions<'_>) -> Suggestion {
    suggest_with_phonetic(keys, crate::phonetic::translate(keys), options)
}

/// Builds the candidate list for a fixed layout word `prefix`.
///
/// A fixed layout has already typed `prefix` into the document in Bengali
/// script, so the first row is that word itself and the dictionary words that
/// start with it follow, ranked by the fixed-layout word list. As in the
/// phonetic list, Space commits the first row unless the user moves the
/// highlight, so typing continues to mean exactly what the user typed.
///
/// ```
/// let list = avro_core::suggestion::suggest_fixed("আম", &Default::default());
/// assert_eq!(list.candidates()[0].text(), "আম");
/// assert!(list.texts().any(|text| text == "আমার"));
/// ```
#[must_use]
pub fn suggest_fixed(prefix: &str, options: &SuggestionOptions<'_>) -> Suggestion {
    let mut candidates: Vec<Candidate> = Vec::new();
    if prefix.is_empty() {
        return Suggestion {
            phonetic: String::new(),
            candidates,
            selected: 0,
        };
    }

    let words: Vec<String> = if options.include_dictionary {
        crate::dict::suggest_fixed(prefix)
    } else {
        Vec::new()
    };
    for (order, word) in words.into_iter().enumerate() {
        let rank = u16::try_from(order).unwrap_or(u16::MAX);
        push(&mut candidates, &word, Origin::Dictionary, rank);
    }

    if options.include_emoji {
        add_emoji(&mut candidates, prefix);
    }

    let learned = options.learned.and_then(|store| store.words_for(prefix));
    if let Some(words) = learned {
        for (word, count) in words {
            match candidates
                .iter_mut()
                .find(|candidate| candidate.text == *word)
            {
                Some(candidate) => candidate.learned = *count,
                None => {
                    push(&mut candidates, word, Origin::Dictionary, u16::MAX);
                    if let Some(added) = candidates.last_mut() {
                        added.learned = *count;
                    }
                }
            }
        }
    }

    candidates.sort();

    let mut pinned: Vec<(&str, Origin)> = Vec::with_capacity(2);
    pinned.push((prefix, Origin::Phonetic));
    let picked = options.picks.and_then(|table| table.get(prefix));
    if let Some(word) = picked {
        pinned.push((word.as_str(), Origin::Dictionary));
    }
    pin(&mut candidates, &pinned);
    candidates.truncate(options.limit.clamp(1, MAX_CANDIDATES));

    Suggestion {
        phonetic: prefix.to_owned(),
        candidates,
        selected: 0,
    }
}

/// Builds the candidate list around `phonetic`, which the active layout has
/// already translated from `keys`.
pub(crate) fn suggest_with_phonetic(
    keys: &str,
    phonetic: String,
    options: &SuggestionOptions<'_>,
) -> Suggestion {
    let mut candidates: Vec<Candidate> = Vec::new();

    if keys.is_empty() {
        return Suggestion {
            phonetic,
            candidates,
            selected: 0,
        };
    }

    let autocorrect = options.autocorrect.and_then(|table| table.get(keys));
    if let Some(word) = autocorrect {
        push(&mut candidates, word, Origin::AutoCorrect, 0);
    }

    // The dictionary returns its words best first: the shipped list is
    // alphabetical, and the compiled word list puts the common words first.
    // A stable sort by distance keeps that order inside one distance, which is
    // what makes a ranked word beat an unranked one the prefix spells as well.
    let words: Vec<String> = if options.include_dictionary {
        crate::dict::suggest(keys)
    } else {
        Vec::new()
    };
    let expands_suffix = options.include_dictionary && words.is_empty();
    // The distance is measured once per word. `sort_by_key` calls its key
    // function on every comparison, so measuring there did the same work a
    // thousand times for a one-letter prefix and cost most of a millisecond.
    let mut ranked: Vec<(usize, String)> = words
        .into_iter()
        .map(|word| (distance(&word, &phonetic), word))
        .collect();
    ranked.sort_by_key(|(edits, _)| *edits);
    for (edits, word) in ranked {
        let rank = u16::try_from(edits * 10).unwrap_or(u16::MAX);
        push(&mut candidates, &word, Origin::Dictionary, rank);
    }

    if options.include_emoji {
        add_emoji(&mut candidates, keys);
    }

    // `riti` also offers the dictionary's base words with the ending the
    // user typed attached, which is how a plural reaches a word the plain
    // transliteration does not spell. It only matters when the whole typed
    // string is not itself a dictionary word: splitting `bhalo` into `bh` +
    // `alo` invents words, splitting `shadhinotagulo` recovers one.
    if expands_suffix {
        for (base, suffix) in crate::dict::split_suffixes(keys) {
            for word in crate::dict::suggest(base) {
                let joined = join_suffix(&word, suffix);
                let rank = u16::try_from(distance(&joined, &phonetic) * 10).unwrap_or(u16::MAX);
                push(&mut candidates, &joined, Origin::Dictionary, rank);
            }
        }
    }

    if options.include_emoji {
        add_emoji(&mut candidates, keys);
    }

    push(&mut candidates, &phonetic, Origin::Phonetic, 10);

    // The word the user picked for these keys stays on offer, so a spelling
    // chosen once can be chosen again. It is only an offer: the highlight is
    // the first row whatever the table says.
    let picked = options.picks.and_then(|table| table.get(keys));
    if let Some(word) = picked {
        push(&mut candidates, word, Origin::Dictionary, 0);
    }

    // Bring in what the user has committed for these keys. A learned word that
    // no other source offered is added, so a choice survives a dictionary that
    // no longer ranks it, and every learned word carries its count into the
    // order below (R-D44). The two pinned rows are decided after this and do
    // not read it: the first row stays the composition's word and the second
    // the raw keys.
    let learned = options.learned.and_then(|store| store.words_for(keys));
    if let Some(words) = learned {
        for (word, count) in words {
            match candidates
                .iter_mut()
                .find(|candidate| candidate.text == *word)
            {
                Some(candidate) => candidate.learned = *count,
                None => {
                    push(&mut candidates, word, Origin::Dictionary, u16::MAX);
                    if let Some(added) = candidates.last_mut() {
                        added.learned = *count;
                    }
                }
            }
        }
    }

    candidates.sort();

    // The first rows are fixed whatever the ranking says, in this order: the
    // word the composition already shows, then the raw keys, then the
    // autocorrect entry, then a remembered pick. See [`pin`] for why none of
    // them can be left to the ranking.
    let mut pinned: Vec<(&str, Origin)> = Vec::with_capacity(4);
    pinned.push((phonetic.as_str(), Origin::Phonetic));
    // Nothing is pushed for the raw keys: `pin` finds the row when some other
    // source already offered it and adds it otherwise, so it lands at index 1
    // and never twice. A row identical to the first one is skipped there.
    if options.include_english && keys != phonetic {
        pinned.push((keys, Origin::English));
    }
    if let Some(word) = autocorrect {
        pinned.push((word.as_str(), Origin::AutoCorrect));
    }
    if let Some(word) = picked {
        pinned.push((word.as_str(), Origin::Dictionary));
    }
    pin(&mut candidates, &pinned);
    // Hard ceiling, not merely a default: shells used to pass 40, which let
    // the native candidate card rasterize up to forty words twice per key and
    // made the glyph cache and transient allocations grow during typing.
    candidates.truncate(options.limit.clamp(1, MAX_CANDIDATES));

    Suggestion {
        phonetic,
        candidates,
        // The first row, always: the list starts where the composition is, and
        // moves only when the user moves it (R-D39).
        selected: 0,
    }
}

/// Puts `pinned` at the front of `candidates`, in the order given, and leaves
/// the ranking of the rest untouched.
///
/// The first row is the word the composition already shows. A popup whose
/// highlight disagrees with the text under the caret invites the user to commit
/// a word they are not looking at, so the transliteration leads even when the
/// dictionary ranks another spelling closer. The raw keys, the autocorrect
/// entry and the remembered pick keep the rows after it, which is where the
/// user can reach them with the arrow keys.
///
/// A pinned row is moved out of the ranked list rather than copied, so it
/// appears exactly once: `a` is the second row and is nowhere else, however
/// many dictionary words the prefix spells. A row identical to one already
/// placed is skipped, which is why the raw keys are not repeated when the
/// transliteration happens to spell them already.
fn pin(candidates: &mut Vec<Candidate>, pinned: &[(&str, Origin)]) {
    let mut ordered: Vec<Candidate> = Vec::with_capacity(candidates.len() + pinned.len());
    for (text, origin) in pinned {
        if text.is_empty() || ordered.iter().any(|candidate| candidate.text == *text) {
            continue;
        }
        match candidates
            .iter()
            .position(|candidate| candidate.text == *text)
        {
            Some(index) => ordered.push(candidates.remove(index)),
            // A row no other source offered - an autocorrect entry whose word
            // the dictionary does not spell for these keys - still belongs in
            // the list.
            None => ordered.push(Candidate::new(
                (*text).to_owned(),
                *origin,
                0,
                ordered.len(),
            )),
        }
    }
    ordered.append(candidates);
    *candidates = ordered;
}

/// Adds the emoji `riti` offers for the keys: the whole term as an emoticon,
/// or the roman word as a shortcode and the dictionary words as Bengali
/// names. Emoji are ranked in the order their table lists them.
fn add_emoji(candidates: &mut Vec<Candidate>, keys: &str) {
    if let Some(emoji) = crate::dict::emoji_for_emoticon(keys) {
        push(candidates, emoji, Origin::Emoji, 1);
        // `riti` keeps the typed term beside the emoji, so the user can still
        // type the emoticon literally.
        push(candidates, keys, Origin::English, 30);
        return;
    }

    let mut rank = 1u16;
    for emoji in crate::dict::emoji_by_name(keys) {
        push(candidates, emoji, Origin::Emoji, rank);
        rank = rank.saturating_add(1);
    }

    // The Bengali name is looked up for the words already offered, not for the
    // transliteration: that is what makes `help` land on `হেল্প`'s 🆘.
    let words: Vec<String> = candidates
        .iter()
        .filter(|candidate| candidate.origin == Origin::Dictionary)
        .map(|candidate| candidate.text.clone())
        .collect();
    for word in words {
        for emoji in crate::dict::emoji_by_bengali(&word) {
            push(candidates, emoji, Origin::Emoji, rank);
            rank = rank.saturating_add(1);
        }
    }
}

/// Attaches a Bengali ending to a Bengali base, by `riti`'s rules:
/// an independent vowel before a kar takes a that-bearer, a final `ৎ`
/// becomes `ত`, and a final `ং` becomes `ঙ`.
#[must_use]
pub fn join_suffix(base: &str, suffix: &str) -> String {
    let mut word = String::with_capacity(base.len() + suffix.len() + 4);
    word.push_str(base);
    match word.chars().last() {
        Some(vowel) if is_vowel(vowel) && suffix.chars().next().is_some_and(is_kar) => {
            word.push('\u{09DF}');
        }
        Some('ৎ') => {
            word.pop();
            word.push('ত');
        }
        Some('ং') => {
            word.pop();
            word.push('ঙ');
        }
        _ => {}
    }
    word.push_str(suffix);
    word
}

/// Vowels, independent and dependent, exactly the set `riti` calls vowels.
fn is_vowel(ch: char) -> bool {
    matches!(
        ch,
        '\u{0985}'..='\u{098C}'
            | '\u{098F}'
            | '\u{0990}'
            | '\u{0993}'
            | '\u{0994}'
            | '\u{09E1}'
            | '\u{09BE}'..='\u{09C4}'
            | '\u{09C7}'
            | '\u{09C8}'
            | '\u{09CB}'
            | '\u{09CC}'
    )
}

/// A dependent vowel sign, the marks a suffix can start with.
fn is_kar(ch: char) -> bool {
    matches!(
        ch,
        '\u{09BE}'..='\u{09C4}' | '\u{09C7}' | '\u{09C8}' | '\u{09CB}' | '\u{09CC}'
    )
}

fn push(candidates: &mut Vec<Candidate>, text: &str, origin: Origin, rank: u16) {
    if text.is_empty() || candidates.iter().any(|candidate| candidate.text == text) {
        return;
    }
    let order = candidates.len();
    candidates.push(Candidate::new(text.to_owned(), origin, rank, order));
}

/// Levenshtein distance over characters.
///
/// `riti` multiplies the distance by ten to rank dictionary words against the
/// transliteration; this is the same metric without pulling in a crate for it.
fn distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];

    for (i, left) in left.chars().enumerate() {
        current[0] = i + 1;
        for (j, right) in right.iter().enumerate() {
            let substitution = previous[j] + usize::from(left != *right);
            current[j + 1] = substitution.min(previous[j + 1] + 1).min(current[j] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }

    previous[right.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_suffix_reaches_a_base_word_the_plain_letters_do_not() {
        // rupantor spells the typed letters as শাধিনতাগুলো; the dictionary
        // base স্বাধীনতা plus গুলো is the word the user meant.
        let list = suggest("shadhinotagulo", &SuggestionOptions::default());
        assert!(list.texts().any(|text| text == "স্বাধীনতাগুলো"), "{list:?}");
    }

    #[test]
    fn the_join_rules_are_the_delphi_engines() {
        assert_eq!(join_suffix("ভালো", "গুলো"), "ভালোগুলো");
        assert_eq!(join_suffix("কথা", "ের"), "কথা\u{09DF}ের");
        assert_eq!(join_suffix("হঠাৎ", "ের"), "হঠাতের");
        assert_eq!(join_suffix("রং", "ের"), "রঙের");
    }

    #[test]
    fn an_emoticon_is_offered_as_an_emoji_beside_itself() {
        let list = suggest(":)", &SuggestionOptions::default());
        assert!(list.texts().any(|text| text == "😃"), "{list:?}");
        assert!(
            list.candidates()
                .iter()
                .any(|candidate| candidate.origin() == Origin::Emoji)
        );
        assert!(
            list.texts().any(|text| text == ":)"),
            "the typed term stays"
        );
    }

    #[test]
    fn a_shortcode_brings_its_emoji() {
        let list = suggest("smile", &SuggestionOptions::default());
        assert!(list.texts().any(|text| text == "😀"), "{list:?}");
    }

    #[test]
    fn a_dictionary_word_brings_its_bengali_emoji() {
        let list = suggest("help", &SuggestionOptions::default());
        assert!(list.texts().any(|text| text == "🆘"), "{list:?}");
    }

    #[test]
    fn emoji_can_be_turned_off() {
        let list = suggest(
            "smile",
            &SuggestionOptions {
                include_emoji: false,
                ..SuggestionOptions::default()
            },
        );
        assert!(
            list.candidates()
                .iter()
                .all(|candidate| candidate.origin() != Origin::Emoji)
        );
    }

    fn keys() -> BTreeMap<String, String> {
        BTreeMap::from([("kkhet".to_owned(), "ক্ষেত".to_owned())])
    }

    #[test]
    fn distance_counts_characters_not_bytes() {
        assert_eq!(distance("কথা", "কথা"), 0);
        assert_eq!(distance("কথা", "কথ"), 1);
        assert_eq!(distance("", "কথা"), 3);
        assert_eq!(distance("kotha", "kotha"), 0);
    }

    #[test]
    fn the_typed_word_leads_and_the_dictionary_follows_it() {
        let list = suggest("bhalo", &SuggestionOptions::default());
        // The transliteration is `ভাল`, which is also a dictionary word, so
        // the dedup keeps one row and the pin puts it first.
        assert_eq!(list.phonetic(), "ভাল");
        assert_eq!(list.candidates()[0].text(), "ভাল");
        assert_eq!(list.selected_text(), Some("ভাল"));
        // The dictionary's own words are still offered, below the pinned row.
        assert!(
            list.candidates()[1..]
                .iter()
                .any(|candidate| candidate.origin() == Origin::Dictionary),
            "{:?}",
            list
        );
    }

    #[test]
    fn a_rank_tie_keeps_the_dictionary_order() {
        // `ভালো` and `ভঅল` are each one edit from the transliteration `ভাল`.
        // The word list ranks `ভালো` as common, so it comes first.
        let list = suggest("bhalo", &SuggestionOptions::default());
        let texts: Vec<&str> = list.texts().collect();
        let common = texts.iter().position(|text| *text == "ভালো").expect("ভালো");
        let rare = texts.iter().position(|text| *text == "ভঅল").expect("ভঅল");
        assert!(common < rare, "{texts:?}");
    }

    #[test]
    fn the_transliteration_is_always_a_candidate() {
        let list = suggest("shadhinota", &SuggestionOptions::default());
        assert!(list.texts().any(|text| text == "স্বাধীনতা"));
        assert_eq!(list.phonetic(), "শাধিনতা");
        assert!(list.texts().any(|text| text == "শাধিনতা"));
    }

    #[test]
    fn english_is_offered_only_when_asked_for() {
        let list = suggest("bhalo", &SuggestionOptions::default());
        assert!(!list.texts().any(|text| text == "bhalo"));

        // Asked for, it is the second row - never last, and never cut by the
        // window: a prefix that spells many dictionary words still shows it.
        for limit in [3usize, 10, 1_000] {
            let options = SuggestionOptions {
                include_english: true,
                limit,
                ..SuggestionOptions::default()
            };
            let list = suggest("bhalo", &options);
            assert_eq!(list.candidates()[1].text(), "bhalo", "limit {limit}");
            let effective = limit.min(MAX_CANDIDATES);
            assert!(list.len() <= effective, "limit {limit}");
            assert!(list.len() > 1, "limit {limit} still offers the pinned rows");
            assert_eq!(
                list.len(),
                effective.min(139),
                "limit {limit} fills its page budget"
            );
        }
    }

    #[test]
    fn a_request_above_the_ceiling_still_fills_multiple_pages() {
        let list = suggest(
            "bhalo",
            &SuggestionOptions {
                include_english: true,
                limit: 1_000,
                ..SuggestionOptions::default()
            },
        );
        assert_eq!(list.len(), MAX_CANDIDATES);
        assert!(list.len() > 6, "more than one popup page is offered");
        assert_eq!(list.candidates()[0].text(), "ভাল");
        assert_eq!(list.candidates()[1].text(), "bhalo");
    }

    /// The options a phonetic shell asks for: the raw keys at row two.
    fn phonetic_shell() -> SuggestionOptions<'static> {
        SuggestionOptions {
            limit: 40,
            include_emoji: true,
            include_english: true,
            ..SuggestionOptions::default()
        }
    }

    #[test]
    fn the_raw_keys_are_the_second_row_after_one_bengali_candidate() {
        // The reported bug: `ami` put `ami` second, but `a` pushed it to third
        // or dropped it, because the ranking sorted `Origin::English` last and
        // the window cut it. It is pinned now, whatever the prefix spells.
        for (keys, first) in [("a", "আ"), ("ami", "আমি"), ("amar", "আমার"), ("bhalo", "ভাল")]
        {
            let list = suggest(keys, &phonetic_shell());
            assert_eq!(list.candidates()[0].text(), first, "{keys} row one");
            assert_eq!(list.candidates()[1].text(), keys, "{keys} row two");
            assert_eq!(
                list.candidates()[1].origin(),
                Origin::English,
                "{keys} row two is the raw input"
            );
            assert_eq!(list.selected(), 0, "{keys} still opens on row one");
        }
    }

    #[test]
    fn the_raw_keys_keep_their_exact_case_and_punctuation() {
        // The row is the buffer as typed, not a lowercased or transliterated
        // form of it: a user who wants `CPU` gets `CPU`.
        for keys in ["Avro", "CPU", "Bangladesh", ":)"] {
            let list = suggest(keys, &phonetic_shell());
            assert_eq!(list.candidates()[1].text(), keys, "{keys}");
        }
    }

    #[test]
    fn the_raw_keys_are_never_offered_twice() {
        // Whichever row the ranking would have put them on, they appear once.
        for keys in ["a", "ami", "amar", "bhalo", "smile", "help", "Avro"] {
            let list = suggest(keys, &phonetic_shell());
            let seen = list.texts().filter(|text| *text == keys).count();
            assert_eq!(
                seen,
                1,
                "{keys} must appear exactly once: {:?}",
                list.texts().collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn the_raw_keys_are_not_repeated_when_the_first_row_already_spells_them() {
        // A key whose transliteration is itself - typing the emoticon `:)`
        // gives `ঃ)`, but a bare `)` spells `)` - must not be duplicated: the
        // rule is "row two", and a row identical to row one is skipped.
        let list = suggest(")", &phonetic_shell());
        assert_eq!(list.candidates()[0].text(), list.phonetic());
        assert_eq!(
            list.texts().filter(|text| *text == list.phonetic()).count(),
            1,
            "{:?}",
            list.texts().collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_learned_word_outranks_one_nobody_chose() {
        // R-D44: `amar` ranks `আমার` above `হামার` by distance. Once the user
        // has committed `হামার` a few times, it leads the Bengali rows - but
        // never the two pinned ones.
        let plain = suggest("amar", &SuggestionOptions::default());
        let plain_hamar = plain
            .texts()
            .position(|text| text == "হামার")
            .expect("the dictionary offers হামার");
        let plain_amar = plain
            .texts()
            .position(|text| text == "আমার")
            .expect("the dictionary offers আমার");
        assert!(
            plain_amar < plain_hamar,
            "{:?}",
            plain.texts().collect::<Vec<_>>()
        );

        let mut learned = LearnedWords::new();
        learned.record("amar", "হামার");
        learned.record("amar", "হামার");
        let options = SuggestionOptions {
            learned: Some(&learned),
            ..SuggestionOptions::default()
        };
        let ranked = suggest("amar", &options);
        let texts: Vec<&str> = ranked.texts().collect();
        let hamar = texts.iter().position(|text| *text == "হামার").expect("হামার");
        let amar = texts.iter().position(|text| *text == "আমার").expect("আমার");
        assert_eq!(
            ranked.candidates()[0].text(),
            ranked.phonetic(),
            "row one is still the composition"
        );
        // `আমার` is the preedit and holds row one; the learned word leads
        // everything after it, which is where it was third before.
        assert_eq!(amar, 0, "the preedit keeps row one");
        assert_eq!(hamar, 1, "the learned word leads the rest: {texts:?}");
        assert!(
            hamar < plain_hamar,
            "learning moved it up: {hamar} was {plain_hamar}"
        );
        assert_eq!(ranked.candidates()[hamar].learned(), 2);
        assert_eq!(ranked.candidates()[amar].learned(), 0);
    }

    #[test]
    fn learning_never_moves_the_two_pinned_rows() {
        // The rule the learned store must not break: row one is the word the
        // composition shows and row two the raw keys, however often another
        // word was chosen.
        let keys = "amar";
        let options = SuggestionOptions {
            include_english: true,
            ..SuggestionOptions::default()
        };
        let mut learned = LearnedWords::new();
        for _ in 0..5 {
            learned.record(keys, "হামার");
            learned.record(keys, "আমারই");
        }
        let options = SuggestionOptions {
            learned: Some(&learned),
            ..options
        };
        let list = suggest(keys, &options);
        assert_eq!(list.candidates()[0].text(), "আমার", "row one is the preedit");
        assert_eq!(
            list.candidates()[1].text(),
            "amar",
            "row two is the raw keys"
        );
        assert_eq!(list.selected(), 0);
    }

    #[test]
    fn a_learned_word_no_dictionary_carries_is_still_offered() {
        // A word the user chose once must not vanish because the shipping
        // dictionary changed: it is offered, at the ranking its choice earned.
        let mut learned = LearnedWords::new();
        learned.record("amar", "কোনোঅভিধানেনেই");
        let options = SuggestionOptions {
            learned: Some(&learned),
            limit: 40,
            ..SuggestionOptions::default()
        };
        let list = suggest("amar", &options);
        let texts: Vec<&str> = list.texts().collect();
        assert!(
            texts.contains(&"কোনোঅভিধানেনেই"),
            "the learned word is offered: {texts:?}"
        );
        assert_eq!(list.candidates()[0].text(), "আমার");
        let found = list
            .candidates()
            .iter()
            .find(|candidate| candidate.text() == "কোনোঅভিধানেনেই")
            .expect("found");
        assert_eq!(found.learned(), 1);
        assert_eq!(found.origin(), Origin::Dictionary);
    }

    #[test]
    fn a_learned_count_beats_a_closer_dictionary_rank() {
        // Two dictionary words: the closer one wins by distance, unless the
        // user has chosen the farther one.
        let mut learned = LearnedWords::new();
        learned.record("bhalo", "ভঅল");
        let options = SuggestionOptions {
            learned: Some(&learned),
            ..SuggestionOptions::default()
        };
        let list = suggest("bhalo", &options);
        let texts: Vec<&str> = list.texts().collect();
        let chosen = texts.iter().position(|text| *text == "ভঅল").expect("ভঅল");
        let closer = texts.iter().position(|text| *text == "ভালো").expect("ভালো");
        assert!(chosen < closer, "{texts:?}");
    }

    #[test]
    fn a_learned_store_for_another_prefix_changes_nothing() {
        let mut learned = LearnedWords::new();
        learned.record("bhalo", "ভালো");
        let plain = suggest("amar", &SuggestionOptions::default());
        let options = SuggestionOptions {
            learned: Some(&learned),
            ..SuggestionOptions::default()
        };
        let with_store = suggest("amar", &options);
        assert_eq!(
            plain.texts().collect::<Vec<_>>(),
            with_store.texts().collect::<Vec<_>>()
        );
    }

    #[test]
    fn an_empty_learned_store_is_the_plain_ranking() {
        let learned = LearnedWords::new();
        let plain = suggest("bhalo", &SuggestionOptions::default());
        let options = SuggestionOptions {
            learned: Some(&learned),
            ..SuggestionOptions::default()
        };
        let with_store = suggest("bhalo", &options);
        assert_eq!(plain, with_store);
    }

    #[test]
    fn a_fixed_layout_word_leads_its_dictionary_suggestions() {
        let list = suggest_fixed("আম", &SuggestionOptions::default());
        assert_eq!(list.candidates()[0].text(), "আম");
        assert_eq!(list.selected(), 0);
        assert!(list.texts().any(|text| text == "আমার"), "{list:?}");
        assert!(
            list.candidates()[1..]
                .iter()
                .all(|candidate| candidate.text().starts_with("আম"))
                || list
                    .candidates()
                    .iter()
                    .any(|candidate| candidate.origin() == Origin::Emoji),
            "{list:?}"
        );
    }

    #[test]
    fn a_fixed_layout_word_has_no_list_before_the_first_character() {
        let list = suggest_fixed("", &SuggestionOptions::default());
        assert!(list.is_empty());
    }

    #[test]
    fn every_prefix_starts_on_the_row_the_editor_shows() {
        // The popup and the composition must never disagree about the word
        // Space commits: `am` grows into `amar`, and every step starts on the
        // transliteration, page one, slot one.
        for keys in ["a", "am", "ama", "amar", "bhalo", "kkhet", "shadhinota"] {
            let list = suggest(keys, &SuggestionOptions::default());
            assert_eq!(list.selected(), 0, "{keys}");
            assert_eq!(
                list.candidates()[0].text(),
                list.phonetic(),
                "{keys} leads with the word under the caret"
            );
        }
    }

    #[test]
    fn the_first_candidate_is_the_preedit_the_engine_shows() {
        // The invariant the popup relies on: row one and the composition under
        // the caret are the same string, so highlighting row one can never
        // invite the user to commit a word they are not looking at.
        use crate::engine::Engine;
        use crate::{KeyEvent, PhoneticEngine};

        for keys in ["a", "am", "ama", "amar", "bhalo", "shadhinota"] {
            let mut engine = PhoneticEngine::default();
            for ch in keys.chars() {
                let _ = engine.key(KeyEvent::text(ch));
            }
            let list = suggest(keys, &SuggestionOptions::default());
            assert_eq!(
                list.candidates()[0].text(),
                engine.preview(),
                "{keys}: the first row must be the preedit"
            );
        }
    }

    #[test]
    fn an_autocorrect_entry_is_offered_after_the_typed_word() {
        // `bhalo` spells `ভাল`; the table asks for `ভালো`. The entry is on
        // offer right behind the typed word and is never the first row, so
        // Space commits `ভাল` and only an explicit move reaches `ভালো`.
        let table = BTreeMap::from([("bhalo".to_owned(), "ভালো".to_owned())]);
        let options = SuggestionOptions {
            autocorrect: Some(&table),
            ..SuggestionOptions::default()
        };
        let list = suggest("bhalo", &options);
        assert_eq!(list.selected(), 0);
        assert_eq!(list.candidates()[0].text(), "ভাল");
        assert_eq!(list.candidates()[1].text(), "ভালো");
        assert_eq!(list.candidates()[1].origin(), Origin::AutoCorrect);
        assert!(
            list.texts().any(|text| text == "ভালো"),
            "the entry stays in the list"
        );
    }

    #[test]
    fn a_remembered_pick_is_offered_but_not_selected() {
        // A pick from an earlier session is a row in the list, not the
        // highlight: typing still starts on the word the composition shows.
        let picks = BTreeMap::from([("bhalo".to_owned(), "ভালো".to_owned())]);
        let options = SuggestionOptions {
            picks: Some(&picks),
            ..SuggestionOptions::default()
        };
        let list = suggest("bhalo", &options);
        assert_eq!(list.selected(), 0);
        assert_eq!(list.candidates()[0].text(), "ভাল");
        assert!(list.texts().any(|text| text == "ভালো"));
    }

    #[test]
    fn an_autocorrect_entry_that_spells_the_typed_word_keeps_the_first_row() {
        // Here the table entry and the transliteration are the same word, so
        // the dedup keeps one row and it leads. That is the requirement's
        // "unless #1 already equals it": there is no second spelling to offer.
        let table = keys();
        let options = SuggestionOptions {
            autocorrect: Some(&table),
            ..SuggestionOptions::default()
        };
        let list = suggest("kkhet", &options);
        assert_eq!(list.selected(), 0);
        assert_eq!(list.candidates()[0].text(), "ক্ষেত");
        assert_eq!(list.phonetic(), "ক্ষেত");
        assert_eq!(list.candidates()[0].origin(), Origin::AutoCorrect);
    }

    #[test]
    fn the_transliteration_leads_with_or_without_the_old_flag() {
        // `phonetic_first` used to be what pinned the row. The pin is the
        // built-in order now, and the flag is kept only for the C ABI.
        for phonetic_first in [false, true] {
            let options = SuggestionOptions {
                phonetic_first,
                ..SuggestionOptions::default()
            };
            let list = suggest("shadhinota", &options);
            assert_eq!(list.selected_text(), Some("শাধিনতা"), "{phonetic_first}");
            assert_eq!(list.candidates()[0].text(), "শাধিনতা");
        }
    }

    #[test]
    fn an_empty_buffer_has_no_candidates() {
        let list = suggest("", &SuggestionOptions::default());
        assert!(list.is_empty());
        assert_eq!(list.phonetic(), "");
    }

    #[test]
    fn the_limit_keeps_the_best_entries() {
        let options = SuggestionOptions {
            limit: 3,
            ..SuggestionOptions::default()
        };
        let list = suggest("bhalo", &options);
        assert!(list.len() <= 3);
        assert!(!list.is_empty());
    }

    #[test]
    fn selection_is_clamped_to_the_list() {
        let mut list = suggest("bhalo", &SuggestionOptions::default());
        list.select(usize::MAX);
        assert_eq!(list.selected(), list.len() - 1);
    }
}
