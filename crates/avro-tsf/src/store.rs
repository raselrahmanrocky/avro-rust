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

use avro_config::AvroConfig;
use avro_core::LearnedWords;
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

/// The file the learned words are read from and written to.
pub const LEARNED_FILE: &str = "learned.json";

/// The folder the shell's own files live in, under `%LOCALAPPDATA%`.
///
/// Local rather than roaming: learning is a cache of what this machine's user
/// has typed, so it is not worth a slow profile sync (R-D44).
#[must_use]
pub fn learned_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("AvroRust"))
}

/// The full path of the learned file, or `None` when the profile has none.
#[must_use]
pub fn learned_path() -> Option<PathBuf> {
    learned_dir().map(|dir| dir.join(LEARNED_FILE))
}

/// Writes `json` to `path` on a background thread, safely.
///
/// Learning happens on a commit, which is inside a key callback: a host must not
/// wait for a disk there, and a profile on a slow or read-only volume must not
/// fail the commit. The write goes to a unique temporary file and is renamed
/// over the target, so a crash or a concurrent write can never leave half a
/// store behind; the thread is detached, because a lost save only costs the last
/// pick.
pub fn save_learned_async(path: PathBuf, json: String) {
    std::thread::spawn(move || {
        let _ = write_atomically(&path, &json);
    });
}

/// Writes `text` to `path` through a temporary file and a rename.
fn write_atomically(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // One temporary name per write, so two saves in flight cannot collide.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let temp = path.with_extension(format!("json.{stamp}.tmp"));
    fs::write(&temp, text)?;
    fs::rename(&temp, path)
}

/// The folder the shell keeps its two tables in.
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
    /// The words the user has committed for prefixes (R-D44).
    learned: LearnedWords,
    /// The typed configuration read from the settings file.
    config: AvroConfig,
    /// The layout JSON document the configuration selects, when it is a fixed
    /// layout.
    layout_json: Option<String>,
    /// The custom ANSI mapping JSON document, when one is configured.
    ansi_mapping_json: Option<String>,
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
    /// Points the store at `dir` and loads the two tables and the settings.
    ///
    /// A missing folder, a missing file and a file that is not a JSON object of
    /// strings all leave the table empty: a broken table must not stop the
    /// user from typing.
    pub fn reload(&self, dir: Option<PathBuf>) {
        self.reload_with(dir, learned_path());
    }

    /// [`reload`](Self::reload) with the learned file named explicitly.
    ///
    /// The two tables live in the roaming profile and the learned store in the
    /// local one, so a single folder cannot name both; this is the form a test
    /// and a shell with its own layout use.
    pub fn reload_with(&self, dir: Option<PathBuf>, learned: Option<PathBuf>) {
        let mut config = AvroConfig::default();
        let mut autocorrect = BTreeMap::new();
        let mut picks = BTreeMap::new();
        let mut theme = ThemePreference::Auto;
        if let Some(dir) = dir.as_deref() {
            let settings = dir.join(SETTINGS_FILE);
            config = read_config(&settings);
            autocorrect = read_table(&dir.join(AUTOCORRECT_FILE));
            picks = read_table(&dir.join(PICKS_FILE));
            theme = read_theme(&settings);
        }
        let layout_json = config.fixed_layout_document();
        let ansi_mapping_json = config.ansi_mapping_document();
        let learned = read_learned(learned.as_deref());
        let mut inner = self
            .inner
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        inner.dir = dir;
        inner.autocorrect = autocorrect;
        inner.picks = picks;
        inner.theme = theme;
        inner.learned = learned;
        inner.config = config;
        inner.layout_json = layout_json;
        inner.ansi_mapping_json = ansi_mapping_json;
    }

    /// The typed configuration read from the settings file.
    #[must_use]
    pub fn config(&self) -> AvroConfig {
        self.inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .config
            .clone()
    }

    /// Whether Bangla typing should ignore the Caps Lock toggle.
    #[must_use]
    pub fn ignore_caps_lock(&self) -> bool {
        self.inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .config
            .fixed_layouts
            .ignore_caps_lock
    }

    /// The fixed-layout TSF inline composition and prediction options.
    #[must_use]
    pub fn fixed_tsf_options(&self) -> crate::fixed_tsf::FixedTsfOptions {
        let inner = self
            .inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner());
        crate::fixed_tsf::FixedTsfOptions::from_config(&inner.config.fixed_layouts)
    }

    /// The configuration version, used to notice a live settings change.
    #[must_use]
    pub fn config_version(&self) -> u64 {
        self.inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .config
            .config_version
    }

    /// Applies the stored configuration to a session: layout document, ANSI
    /// mapping, style, output mode, typing flags and phonetic options.
    ///
    /// A refused record (a broken custom layout or mapping file) leaves the
    /// session as it was.
    pub fn apply_to(&self, session: &mut avro_core::Session) {
        let inner = self
            .inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner());
        let settings = inner.config.engine_settings();
        let layout_json = inner.layout_json.as_deref();
        let ansi_json = inner.ansi_mapping_json.as_deref();
        let _ = session.apply_settings(&settings, layout_json, ansi_json);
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

    /// The words the user has committed for prefixes, which a session is
    /// seeded with at activation (R-D44).
    #[must_use]
    pub fn learned(&self) -> LearnedWords {
        self.inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .learned
            .clone()
    }

    /// Records a committed candidate and answers the JSON to persist.
    ///
    /// `None` means nothing was learned - an empty prefix or word - so a caller
    /// has no file to write. The store is updated here, in memory, and the
    /// caller decides when the bytes reach a disk.
    pub fn learn(&self, keys: &str, word: &str) -> Option<String> {
        let mut inner = self
            .inner
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        inner
            .learned
            .record(keys, word)
            .then(|| inner.learned.to_json())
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

/// Reads the typed configuration from the settings root, migrating the flat
/// `dialog` object when no typed config exists yet.
fn read_config(path: &Path) -> AvroConfig {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|root| AvroConfig::from_settings_value(&root).ok())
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

/// Reads the learned store, treating every failure as an empty store.
///
/// The file is this shell's own, written by [`save_learned_async`]; a missing
/// file, an unreadable one and one that is not the shape `LearnedWords` writes
/// all leave the store empty, so a corrupt cache costs one session of learning
/// rather than the IME (R-D44).
fn read_learned(path: Option<&Path>) -> LearnedWords {
    path.and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| LearnedWords::from_json(&text))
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
    fn a_learned_word_is_remembered_and_written_atomically() {
        // R-D44: the shell owns the file. The store records the pick in memory,
        // answers the JSON, and writes it through a temporary file so a crash
        // cannot leave half a store behind.
        let dir = folder("learned");
        let store = Store::default();
        store.reload_with(Some(dir.clone()), Some(dir.join(LEARNED_FILE)));

        // Nothing learned yet.
        assert!(store.learned().is_empty());
        assert!(store.learn("amar", "হামার").is_some());
        assert_eq!(store.learned().count("amar", "হামার"), 1);
        // A choice with no prefix or no word is not a choice.
        assert!(store.learn("", "হামার").is_none());
        assert!(store.learn("amar", "").is_none());

        let json = store.learn("amar", "হামার").expect("the second pick");
        let path = dir.join(LEARNED_FILE);
        save_learned_async(path.clone(), json);

        // The write is on a background thread, so wait for the file to appear.
        let mut waited = 0;
        while !path.exists() && waited < 200 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            waited += 1;
        }
        assert!(path.exists(), "the learned file was written");

        // A fresh store reads it back.
        let reloaded = Store::default();
        reloaded.reload_with(Some(dir.clone()), Some(dir.join(LEARNED_FILE)));
        assert_eq!(reloaded.learned().count("amar", "হামার"), 2);
        assert!(reloaded.learned().count("amar", "আমার") == 0);

        // No temporary file is left behind.
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("the folder is readable")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_learned_file_reads_as_an_empty_store() {
        // A corrupt cache costs one session of learning, never the IME. The
        // learned file is named explicitly because the real one lives in the
        // local profile, not beside the two tables.
        let dir = folder("learned-broken");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(LEARNED_FILE), "not json").unwrap();
        let store = Store::default();
        store.reload_with(Some(dir.clone()), Some(dir.join(LEARNED_FILE)));
        assert!(store.learned().is_empty());
        // ...and a pick still records, replacing the broken file next time.
        assert!(store.learn("amar", "আমার").is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_two_tables_are_read_from_their_files() {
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
    fn the_stored_config_applies_a_fixed_layout_and_output_mode_to_a_session() {
        let dir = folder("config-apply");
        fs::create_dir_all(&dir).unwrap();
        // Point at an explicit legacy Probhat document so an installed studio
        // preset sharing the display name cannot change what this test loads.
        let layout_path = dir.join("legacy-probhat.json");
        fs::write(
            &layout_path,
            avro_config::shipped_layout_document("Probhat").expect("legacy Probhat is shipped"),
        )
        .unwrap();
        let root = serde_json::json!({
            "config": {
                "config_version": 4,
                "fixed_layouts": {
                    "layout_id": "Probhat",
                    "layout_name": "Probhat",
                    "style": "modern",
                    "custom_layout_path": layout_path.to_string_lossy()
                },
                "output": { "output_mode": "unicode" }
            }
        });
        fs::write(
            dir.join(SETTINGS_FILE),
            serde_json::to_string(&root).unwrap(),
        )
        .unwrap();
        let store = store_in(&dir);
        assert_eq!(store.config_version(), 4);
        let phonetic = avro_core::layout::Layout::new(
            avro_core::LayoutId::from(avro_core::dispatch::PHONETIC_LAYOUT_ID),
            "Avro Phonetic",
        );
        let mut session = avro_core::Session::new(phonetic).expect("phonetic opens");
        store.apply_to(&mut session);
        assert_eq!(session.layout().as_str(), "Probhat");
        assert_eq!(session.mode(), avro_core::OutputMode::Unicode);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_legacy_dialog_switch_to_ansi_reaches_the_session() {
        let dir = folder("config-dialog");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(SETTINGS_FILE),
            r#"{"dialog": {"output_as_ansi": true, "fixed_typing_style": 1}}"#,
        )
        .unwrap();
        let store = store_in(&dir);
        let phonetic = avro_core::layout::Layout::new(
            avro_core::LayoutId::from(avro_core::dispatch::PHONETIC_LAYOUT_ID),
            "Avro Phonetic",
        );
        let mut session = avro_core::Session::new(phonetic).expect("phonetic opens");
        store.apply_to(&mut session);
        assert_eq!(session.mode(), avro_core::OutputMode::Ansi);
        assert_eq!(session.style(), avro_core::TypingStyle::Old);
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
