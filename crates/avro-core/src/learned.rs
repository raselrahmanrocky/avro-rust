//! The words a user has chosen for a phonetic prefix (`docs/DECISIONS.md`
//! R-D44).
//!
//! The Pascal engine learned a candidate every time the user picked one, so the
//! word they chose came back at the top of the list the next time they typed the
//! same keys. This module is that memory, and nothing else: a map from the typed
//! prefix to the words committed for it and how often, with two serializations.
//!
//! `avro-core` does no I/O, so a shell reads the file and hands the text to
//! [`LearnedWords::from_json`]; it writes back what [`LearnedWords::to_json`]
//! answers. Nothing here opens a path, and a test can pin the whole store
//! without a temporary file.

use std::collections::BTreeMap;

/// The most `(prefix, word)` pairs the store keeps.
///
/// A real profile reaches a few thousand; the cap is what stops a file that
/// grew for years from being parsed on every activation.
pub const LEARNED_CAPACITY: usize = 4096;

/// One pair's count stops here, so a store that is never pruned cannot
/// overflow its counters.
pub const LEARNED_MAX_COUNT: u32 = 1_000;

/// The words the user has committed from the candidate list, per prefix.
///
/// The outer key is the ASCII typed since the word began (`amar`), the inner one
/// the word committed for it (`হামার`), and the value how many times that pair
/// was chosen. A pair's count is what ranks it: a word chosen twice beats a word
/// chosen once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LearnedWords {
    entries: BTreeMap<String, BTreeMap<String, u32>>,
}

impl LearnedWords {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether nothing has been learned yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many distinct prefixes have a remembered word.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// How many `(prefix, word)` pairs the store holds.
    #[must_use]
    pub fn pair_count(&self) -> usize {
        self.entries.values().map(BTreeMap::len).sum()
    }

    /// Records one choice, and answers whether the store changed.
    ///
    /// An empty prefix or an empty word is not a choice and is refused, so a
    /// shell that calls this on a key with no composition does not invent an
    /// entry. At [`LEARNED_CAPACITY`] the least-used pair is evicted first.
    pub fn record(&mut self, keys: &str, word: &str) -> bool {
        if keys.is_empty() || word.is_empty() {
            return false;
        }
        // A pair that is already there only needs its counter raised.
        if let Some(count) = self
            .entries
            .get_mut(keys)
            .and_then(|words| words.get_mut(word))
        {
            *count = count.saturating_add(1).min(LEARNED_MAX_COUNT);
            return true;
        }
        if self.pair_count() >= LEARNED_CAPACITY {
            self.evict_least_used();
        }
        self.entries
            .entry(keys.to_owned())
            .or_default()
            .insert(word.to_owned(), 1);
        true
    }

    /// Drops the pair with the lowest count, breaking a tie by key order so the
    /// eviction is deterministic.
    fn evict_least_used(&mut self) {
        let mut victim: Option<(u32, String, String)> = None;
        for (keys, words) in &self.entries {
            for (word, count) in words {
                // Lowest count first; on a tie the smallest prefix, so the same
                // pairs are evicted on every platform and in every run.
                let worse = match &victim {
                    None => true,
                    Some((worst, worst_keys, worst_word)) => {
                        count < worst || (count == worst && (keys, word) < (worst_keys, worst_word))
                    }
                };
                if worse {
                    victim = Some((*count, keys.clone(), word.clone()));
                }
            }
        }
        let Some((_, keys, word)) = victim else {
            return;
        };
        if let Some(words) = self.entries.get_mut(&keys) {
            words.remove(&word);
            if words.is_empty() {
                self.entries.remove(&keys);
            }
        }
    }

    /// How many times `word` has been chosen for `keys`.
    #[must_use]
    pub fn count(&self, keys: &str, word: &str) -> u32 {
        self.entries
            .get(keys)
            .and_then(|words| words.get(word))
            .copied()
            .unwrap_or(0)
    }

    /// The words remembered for `keys`, with their counts.
    #[must_use]
    pub fn words_for(&self, keys: &str) -> Option<&BTreeMap<String, u32>> {
        self.entries.get(keys)
    }

    /// Forgets every choice.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// The store as the JSON a shell writes.
    ///
    /// The shape is an object of objects, which is what a reader can inspect by
    /// hand:
    ///
    /// ```json
    /// {"amar": {"আমার": 3, "হামার": 1}}
    /// ```
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut outer = serde_json::Map::with_capacity(self.entries.len());
        for (keys, words) in &self.entries {
            let mut inner = serde_json::Map::with_capacity(words.len());
            for (word, count) in words {
                inner.insert(word.clone(), serde_json::Value::from(*count));
            }
            outer.insert(keys.clone(), serde_json::Value::Object(inner));
        }
        serde_json::to_string(&serde_json::Value::Object(outer)).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Reads what [`to_json`](Self::to_json) wrote.
    ///
    /// Answers `None` for anything that is not that shape: a shell keeps its
    /// empty store rather than failing to start, and a hand-edited file with a
    /// typo costs the user one session of learning, not their IME.
    #[must_use]
    pub fn from_json(text: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        let outer = value.as_object()?;
        let mut entries: BTreeMap<String, BTreeMap<String, u32>> = BTreeMap::new();
        for (keys, words) in outer {
            if keys.is_empty() {
                continue;
            }
            let words = words.as_object()?;
            let mut inner = BTreeMap::new();
            for (word, count) in words {
                let count = count.as_u64()?;
                if word.is_empty() || count == 0 {
                    continue;
                }
                let count = u32::try_from(count).unwrap_or(LEARNED_MAX_COUNT);
                inner.insert(word.clone(), count.min(LEARNED_MAX_COUNT));
            }
            if !inner.is_empty() {
                entries.insert(keys.clone(), inner);
            }
        }
        Some(Self { entries })
    }

    /// The same store as tab-separated text, one `prefix<TAB>word<TAB>count`
    /// line per pair.
    ///
    /// This is the format a user can edit in Notepad, which is why it exists
    /// beside the JSON.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for (keys, words) in &self.entries {
            for (word, count) in words {
                text.push_str(keys);
                text.push('\t');
                text.push_str(word);
                text.push('\t');
                text.push_str(&count.to_string());
                text.push('\n');
            }
        }
        text
    }

    /// Reads what [`to_text`](Self::to_text) wrote, skipping lines it cannot
    /// understand.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        let mut store = Self::new();
        for line in text.lines() {
            let mut fields = line.split('\t');
            let (Some(keys), Some(word), Some(count)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let Ok(count) = count.trim().parse::<u32>() else {
                continue;
            };
            if keys.is_empty() || word.is_empty() || count == 0 {
                continue;
            }
            store
                .entries
                .entry(keys.to_owned())
                .or_default()
                .insert(word.to_owned(), count.min(LEARNED_MAX_COUNT));
        }
        store
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_counted() {
        let mut store = LearnedWords::new();
        assert!(store.is_empty());
        assert_eq!(store.count("amar", "হামার"), 0);

        assert!(store.record("amar", "হামার"));
        assert_eq!(store.count("amar", "হামার"), 1);
        assert!(store.record("amar", "হামার"));
        assert_eq!(store.count("amar", "হামার"), 2);
        assert_eq!(store.len(), 1, "one prefix");
        assert_eq!(store.pair_count(), 1);

        store.record("amar", "আমার");
        assert_eq!(store.pair_count(), 2);
        // A different prefix is its own entry.
        store.record("bhalo", "ভালো");
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn an_empty_choice_is_not_a_choice() {
        let mut store = LearnedWords::new();
        assert!(!store.record("", "আমার"));
        assert!(!store.record("amar", ""));
        assert!(store.is_empty());
    }

    #[test]
    fn a_count_stops_at_the_cap() {
        let mut store = LearnedWords::new();
        for _ in 0..(LEARNED_MAX_COUNT + 10) {
            store.record("amar", "আমার");
        }
        assert_eq!(store.count("amar", "আমার"), LEARNED_MAX_COUNT);
    }

    #[test]
    fn the_store_never_grows_past_its_capacity() {
        let mut store = LearnedWords::new();
        // Fill it exactly, each pair chosen a different number of times so the
        // eviction order is known.
        for index in 0..LEARNED_CAPACITY {
            let keys = format!("k{index}");
            assert!(store.record(&keys, "শব্দ"));
        }
        assert_eq!(store.pair_count(), LEARNED_CAPACITY);
        assert_eq!(store.count("k0", "শব্দ"), 1);

        // One more pair evicts the first one, which is the oldest and lowest.
        assert!(store.record("new", "শব্দ"));
        assert_eq!(store.pair_count(), LEARNED_CAPACITY);
        assert_eq!(store.count("new", "শব্দ"), 1);
        assert_eq!(store.count("k0", "শব্দ"), 0, "the least used pair went");
    }

    #[test]
    fn a_used_pair_survives_an_eviction() {
        let mut store = LearnedWords::new();
        for index in 0..LEARNED_CAPACITY {
            store.record(&format!("k{index}"), "শব্দ");
        }
        // Choose `k0` twice more, so it is no longer the least used.
        store.record("k0", "শব্দ");
        store.record("k0", "শব্দ");
        store.record("new", "শব্দ");
        assert_eq!(store.count("k0", "শব্দ"), 3, "the used pair stayed");
        assert_eq!(store.count("k1", "শব্দ"), 0, "the next least used went");
    }

    #[test]
    fn the_json_round_trips() {
        let mut store = LearnedWords::new();
        store.record("amar", "হামার");
        store.record("amar", "হামার");
        store.record("amar", "আমার");
        store.record("bhalo", "ভালো");
        let json = store.to_json();
        assert!(json.starts_with('{') && json.ends_with('}'), "{json}");
        assert_eq!(LearnedWords::from_json(&json), Some(store));
    }

    #[test]
    fn an_empty_store_round_trips_too() {
        let store = LearnedWords::new();
        assert_eq!(store.to_json(), "{}");
        assert_eq!(LearnedWords::from_json("{}"), Some(LearnedWords::new()));
    }

    #[test]
    fn a_broken_file_reads_as_none_not_as_a_panic() {
        for broken in [
            "",
            "not json",
            "[]",
            "3",
            r#"{"amar": "আমার"}"#,
            r#"{"amar": {"হামার": "twice"}}"#,
            r#"{"amar": {"হামার": -1}}"#,
        ] {
            assert!(
                LearnedWords::from_json(broken).is_none(),
                "{broken:?} must not parse"
            );
        }
        // A row with no prefix is skipped, not fatal: the file still loads.
        assert_eq!(
            LearnedWords::from_json(r#"{"": {"হামার": 1}}"#),
            Some(LearnedWords::new())
        );
        // A file with a bad row inside a good one keeps the good rows.
        let partial = LearnedWords::from_json(r#"{"amar": {"হামার": 2}, "bhalo": {"": 0}}"#)
            .expect("the outer shape is right");
        assert_eq!(partial.count("amar", "হামার"), 2);
        assert_eq!(partial.len(), 1);
    }

    #[test]
    fn the_text_round_trips_and_skips_noise() {
        let mut store = LearnedWords::new();
        store.record("amar", "হামার");
        store.record("bhalo", "ভালো");
        let text = store.to_text();
        assert!(text.contains("amar\tহামার\t1"), "{text}");
        assert_eq!(LearnedWords::from_text(&text), store);

        let noisy = "amar\tহামার\t3\n\nnot a line\nbhalo\tভালো\tzero\n\tx\t1\nk\tv\t2\n";
        let parsed = LearnedWords::from_text(noisy);
        assert_eq!(parsed.count("amar", "হামার"), 3);
        assert_eq!(parsed.count("k", "v"), 2);
        assert_eq!(parsed.len(), 2);
    }

    #[test]
    fn a_store_can_be_cleared() {
        let mut store = LearnedWords::new();
        store.record("amar", "আমার");
        store.clear();
        assert!(store.is_empty());
        assert_eq!(store.count("amar", "আমার"), 0);
    }
}
