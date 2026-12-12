//! The key → word tables the shell keeps in the user's profile.
//!
//! `avro-core` builds a candidate list from maps it never owns (R-D26): the
//! autocorrect entries and the words the user picked arrive as `&BTreeMap`
//! values in [`avro_core::SuggestionOptions`]. This module owns the two files,
//! their format and their folder, and it is the only part of the shell that
//! writes user data.
//!
//! The format is a JSON object of keys to words:
//!
//! ```json
//! {"amar": "অ্যাম্বার", "kemon": "কেমন"}
//! ```
//!
//! `%APPDATA%\Avro\autocorrect.json` is read at activation and never written;
//! `%APPDATA%\Avro\picks.json` is read at activation and written whenever the
//! user chooses a row from the candidate list (R-D36).

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{RwLock, RwLockReadGuard};

use avro_ui::candidate_model::ThemePreference;

/// The file the autocorrect table is read from.
pub const AUTOCORRECT_FILE: &str = "autocorrect.json";

/// The file the learned picks are read from and written to.
pub const PICKS_FILE: &str = "picks.json";

/// The file the user's settings are read from.
///
/// It is a JSON object with the keys the shell understands; today that is
/// `theme` (`"auto"`, `"light"` or `"dark"`), and every other key is ignored so
/// a file written by a later version still loads (R-D41).
pub const SETTINGS_FILE: &str = "settings.json";

/// The folder the shell keeps its tables in.
///
/// It is the folder the Pascal Avro keeps its data in, so an existing
/// `autocorrect.json` is picked up as it is. `None` means the profile has no
/// roaming folder, and then the tables only live in memory.
#[must_use]
pub fn default_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("Avro"))
}

/// Everything the store keeps, under one lock.
#[derive(Default)]
struct Inner {
    dir: Option<PathBuf>,
    autocorrect: BTreeMap<String, String>,
    picks: BTreeMap<String, String>,
    /// What the user asked the candidate card to look like.
    theme: ThemePreference,
}

/// Both tables, read-only, for as long as the value is alive.
pub struct Tables<'a> {
    guard: RwLockReadGuard<'a, Inner>,
}

impl Tables<'_> {
    /// The autocorrect entries: ASCII keys to the Bengali word they mean.
    #[must_use]
    pub fn autocorrect(&self) -> &BTreeMap<String, String> {
        &self.guard.autocorrect
    }

    /// What the user picked the last time these keys were typed.
    #[must_use]
    pub fn picks(&self) -> &BTreeMap<String, String> {
        &self.guard.picks
    }
}

/// The autocorrect entries and the words the user picked.
///
/// The tables live in memory and a file is only touched by [`Store::reload`]
/// and [`Store::record_pick`], so typing never waits for a disk.
#[derive(Default)]
pub struct Store {
    inner: RwLock<Inner>,
}

impl Store {
    /// Points the store at `dir` and loads both files from it.
    ///
    /// A missing folder, a missing file and a file that is not a JSON object of
    /// strings all leave the table empty: a broken table must not stop the
    /// user from typing.
    pub fn reload(&self, dir: Option<PathBuf>) {
        let (autocorrect, picks, theme) = match dir.as_deref() {
            Some(dir) => (
                read_table(&dir.join(AUTOCORRECT_FILE)),
                read_table(&dir.join(PICKS_FILE)),
                read_theme(&dir.join(SETTINGS_FILE)),
            ),
            None => (BTreeMap::new(), BTreeMap::new(), ThemePreference::Auto),
        };
        let mut inner = self
            .inner
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        inner.dir = dir;
        inner.autocorrect = autocorrect;
        inner.picks = picks;
        inner.theme = theme;
    }

    /// The theme the user asked the candidate card to be drawn in.
    ///
    /// A missing file, a missing key or a value that is not one of `auto`,
    /// `light` and `dark` all read as [`ThemePreference::Auto`], which follows
    /// Windows (R-D41).
    #[must_use]
    pub fn theme_preference(&self) -> ThemePreference {
        self.inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .theme
    }

    /// The two tables for a candidate list.
    #[must_use]
    pub fn tables(&self) -> Tables<'_> {
        Tables {
            guard: self
                .inner
                .read()
                .unwrap_or_else(|poison| poison.into_inner()),
        }
    }

    /// The word a finished word commits for `keys`.
    ///
    /// The autocorrect table wins: an entry there is the user saying what the
    /// keys always mean. Otherwise the word they picked last time is committed,
    /// which is what makes a chosen candidate stick.
    #[must_use]
    pub fn word_for(&self, keys: &str) -> Option<String> {
        if keys.is_empty() {
            return None;
        }
        let inner = self
            .inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner());
        inner
            .autocorrect
            .get(keys)
            .or_else(|| inner.picks.get(keys))
            .cloned()
    }

    /// Remembers that the user chose `text` for `keys`.
    ///
    /// At most one write happens: choosing the same word again only updates
    /// memory. A failed write still leaves the pick in memory for this
    /// session, because the word the user chose is the right one regardless of
    /// whether it can be stored.
    ///
    /// Returns whether the pick changed.
    pub fn record_pick(&self, keys: &str, text: &str) -> bool {
        if keys.is_empty() || text.is_empty() {
            return false;
        }
        let mut inner = self
            .inner
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        // The word is already what these keys give, either because the user
        // picked it before or because an autocorrect entry says so. Writing it
        // again would only copy the table entry into the picks file.
        let current = inner
            .autocorrect
            .get(keys)
            .or_else(|| inner.picks.get(keys));
        if current.is_some_and(|current| current == text) {
            return false;
        }
        inner.picks.insert(keys.to_owned(), text.to_owned());
        if let Some(dir) = inner.dir.as_deref() {
            let _ = write_table(&dir.join(PICKS_FILE), &inner.picks);
        }
        true
    }
}

/// Reads one table, treating every failure as an empty table.
fn read_table(path: &Path) -> BTreeMap<String, String> {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Reads the `theme` key out of the settings file.
///
/// The file is a JSON object and only `theme` is read; an unreadable file, a
/// file of another shape, a missing key and a value the shell does not know all
/// answer [`ThemePreference::Auto`]. A settings file can never stop the card
/// from being drawn.
fn read_theme(path: &Path) -> ThemePreference {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .as_ref()
        .and_then(|value| value.get("theme"))
        .and_then(serde_json::Value::as_str)
        .and_then(ThemePreference::parse)
        .unwrap_or_default()
}

/// Writes one table next to its target and then moves it into place, so a
/// crash cannot leave a half-written table behind.
fn write_table(path: &Path, table: &BTreeMap<String, String>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut text = serde_json::to_string_pretty(table).map_err(io::Error::other)?;
    text.push('\n');
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, text)?;
    fs::rename(&temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder that starts empty and is removed by the test that made it.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("avro-store-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn store_in(dir: &Path) -> Store {
        let store = Store::default();
        store.reload(Some(dir.to_path_buf()));
        store
    }

    #[test]
    fn a_missing_folder_starts_empty() {
        let dir = folder("missing");
        let store = store_in(&dir);
        assert!(store.tables().autocorrect().is_empty());
        assert!(store.tables().picks().is_empty());
        assert_eq!(store.word_for("amar"), None);
        assert_eq!(store.word_for(""), None);
    }

    #[test]
    fn the_settings_file_chooses_the_theme() {
        let dir = folder("theme");
        fs::create_dir_all(&dir).unwrap();
        // No file at all: the card follows Windows.
        assert_eq!(store_in(&dir).theme_preference(), ThemePreference::Auto);

        for (written, expected) in [
            (r#"{"theme": "light"}"#, ThemePreference::Light),
            (r#"{"theme": "dark"}"#, ThemePreference::Dark),
            (r#"{"theme": "auto"}"#, ThemePreference::Auto),
            (r#"{"theme": "Dark"}"#, ThemePreference::Dark),
            // Unknown keys are ignored, so a newer file still loads.
            (
                r#"{"theme": "light", "future": true}"#,
                ThemePreference::Light,
            ),
            // A value the shell does not know, a missing key, a broken file and
            // a file of another shape all fall back to `Auto`: a settings file
            // must never stop the card from being drawn.
            (r#"{"theme": "sepia"}"#, ThemePreference::Auto),
            (r#"{"other": "light"}"#, ThemePreference::Auto),
            (r#"{"theme": 7}"#, ThemePreference::Auto),
            ("not json", ThemePreference::Auto),
            ("[]", ThemePreference::Auto),
        ] {
            fs::write(dir.join(SETTINGS_FILE), written).unwrap();
            assert_eq!(store_in(&dir).theme_preference(), expected, "{written}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tables_are_read_from_their_files() {
        let dir = folder("read");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(AUTOCORRECT_FILE), r#"{"kemon": "কেমন"}"#).unwrap();
        fs::write(dir.join(PICKS_FILE), r#"{"amar": "অ্যাম্বার"}"#).unwrap();
        let store = store_in(&dir);
        assert_eq!(store.word_for("kemon").as_deref(), Some("কেমন"));
        assert_eq!(store.word_for("amar").as_deref(), Some("অ্যাম্বার"));
        assert_eq!(store.tables().autocorrect().len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pick_is_written_and_read_back() {
        let dir = folder("pick");
        let store = store_in(&dir);
        assert!(store.record_pick("amar", "অ্যাম্বার"));
        assert_eq!(store.word_for("amar").as_deref(), Some("অ্যাম্বার"));
        let reloaded = store_in(&dir);
        assert_eq!(reloaded.word_for("amar").as_deref(), Some("অ্যাম্বার"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_autocorrect_entry_wins_over_the_pick() {
        let dir = folder("wins");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(AUTOCORRECT_FILE), r#"{"amar": "আমার"}"#).unwrap();
        let store = store_in(&dir);
        assert!(store.record_pick("amar", "অ্যাম্বার"));
        assert_eq!(store.word_for("amar").as_deref(), Some("আমার"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_file_is_ignored() {
        let dir = folder("broken");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(PICKS_FILE), "{not json").unwrap();
        fs::write(dir.join(AUTOCORRECT_FILE), r#"["amar"]"#).unwrap();
        let store = store_in(&dir);
        assert!(store.tables().picks().is_empty());
        assert!(store.tables().autocorrect().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn remembering_the_same_pick_again_writes_nothing() {
        let dir = folder("same");
        let store = store_in(&dir);
        assert!(store.record_pick("amar", "অ্যাম্বার"));
        assert!(!store.record_pick("amar", "অ্যাম্বার"));
        assert!(!store.record_pick("", "অ্যাম্বার"));
        assert!(!store.record_pick("amar", ""));
        assert!(store.record_pick("amar", "আমার"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pick_matching_the_autocorrect_entry_is_not_written() {
        let dir = folder("matching");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(AUTOCORRECT_FILE), r#"{"kemon": "কেমন"}"#).unwrap();
        let store = store_in(&dir);
        assert!(!store.record_pick("kemon", "কেমন"));
        assert!(!dir.join(PICKS_FILE).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pick_leaves_the_autocorrect_file_alone() {
        let dir = folder("alone");
        fs::create_dir_all(&dir).unwrap();
        let table = r#"{"kemon": "কেমন"}"#;
        fs::write(dir.join(AUTOCORRECT_FILE), table).unwrap();
        let store = store_in(&dir);
        assert!(store.record_pick("amar", "অ্যাম্বার"));
        assert_eq!(
            fs::read_to_string(dir.join(AUTOCORRECT_FILE)).unwrap(),
            table
        );
        let reloaded = store_in(&dir);
        assert_eq!(reloaded.word_for("kemon").as_deref(), Some("কেমন"));
        assert_eq!(reloaded.word_for("amar").as_deref(), Some("অ্যাম্বার"));
        let _ = fs::remove_dir_all(&dir);
    }
}
