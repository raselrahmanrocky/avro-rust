//! The hook's copy of the settings file and typing tables.
//!
//! The hook is a separate process from every hosting application, so it reads
//! the same `%APPDATA%\Avro\settings.json` the settings UI writes and applies
//! it to its own [`Session`] through the shared [`AvroConfig::engine_settings`]
//! mapping. A version check against [`avro_ipc`] triggers a reload when the
//! dialog applies new settings, so the hook picks them up without a restart.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{RwLock, RwLockReadGuard};

use avro_config::AvroConfig;
use avro_core::Session;

/// The settings file, shared with the UI and TSF shells.
pub const SETTINGS_FILE: &str = "settings.json";
/// The autocorrect table read from the profile folder.
pub const AUTOCORRECT_FILE: &str = "autocorrect.json";
/// The picked candidates table read from the profile folder.
pub const PICKS_FILE: &str = "picks.json";

/// `%APPDATA%\Avro`, the folder the settings file and tables live in.
#[must_use]
pub fn default_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("Avro"))
}

#[derive(Default)]
struct Inner {
    config: AvroConfig,
    layout_json: Option<String>,
    ansi_mapping_json: Option<String>,
    autocorrect: BTreeMap<String, String>,
    picks: BTreeMap<String, String>,
}

/// The hook's read-mostly view of the configuration and tables.
#[derive(Default)]
pub struct HookStore {
    inner: RwLock<Inner>,
}

impl HookStore {
    /// Loads the settings and tables from the user's profile folder.
    pub fn reload(&self) {
        self.reload_with(default_dir());
    }

    /// Loads from an explicit folder; used by tests and custom profiles.
    pub fn reload_with(&self, dir: Option<PathBuf>) {
        let mut config = AvroConfig::default();
        let mut autocorrect = BTreeMap::new();
        let mut picks = BTreeMap::new();
        if let Some(dir) = dir.as_deref() {
            config = read_config(&dir.join(SETTINGS_FILE));
            autocorrect = read_table(&dir.join(AUTOCORRECT_FILE));
            picks = read_table(&dir.join(PICKS_FILE));
        }
        let layout_json = config.fixed_layout_document();
        let ansi_mapping_json = config.ansi_mapping_document();
        let mut inner = self
            .inner
            .write()
            .unwrap_or_else(|poison| poison.into_inner());
        inner.config = config;
        inner.layout_json = layout_json;
        inner.ansi_mapping_json = ansi_mapping_json;
        inner.autocorrect = autocorrect;
        inner.picks = picks;
    }

    /// A copy of the typed configuration currently loaded.
    #[must_use]
    pub fn config(&self) -> AvroConfig {
        self.inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .config
            .clone()
    }

    /// The configuration version, compared against [`avro_ipc::current_version`].
    #[must_use]
    pub fn config_version(&self) -> u64 {
        self.inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
            .config
            .config_version
    }

    /// Applies the loaded configuration to a session.
    ///
    /// A refused record (a broken custom layout or mapping file) leaves the
    /// session as it was.
    pub fn apply_to(&self, session: &mut Session) {
        let inner = self
            .inner
            .read()
            .unwrap_or_else(|poison| poison.into_inner());
        let settings = inner.config.engine_settings();
        let _ = session.apply_settings(
            &settings,
            inner.layout_json.as_deref(),
            inner.ansi_mapping_json.as_deref(),
        );
    }

    /// The autocorrect and picks tables for suggestion building.
    #[must_use]
    pub fn tables(&self) -> HookTables<'_> {
        HookTables {
            guard: self
                .inner
                .read()
                .unwrap_or_else(|poison| poison.into_inner()),
        }
    }
}

/// Borrowed view of the hook's suggestion tables.
pub struct HookTables<'a> {
    guard: RwLockReadGuard<'a, Inner>,
}

impl HookTables<'_> {
    /// The autocorrect entries.
    #[must_use]
    pub fn autocorrect(&self) -> &BTreeMap<String, String> {
        &self.guard.autocorrect
    }

    /// The user's picked candidates.
    #[must_use]
    pub fn picks(&self) -> &BTreeMap<String, String> {
        &self.guard.picks
    }
}

fn read_config(path: &Path) -> AvroConfig {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|root| AvroConfig::from_settings_value(&root).ok())
        .unwrap_or_default()
}

fn read_table(path: &Path) -> BTreeMap<String, String> {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use avro_core::dispatch::PHONETIC_LAYOUT_ID;
    use avro_core::layout::{Layout, LayoutId};

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("avro-hook-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp folder");
        dir
    }

    #[test]
    fn a_missing_folder_loads_the_default_config() {
        let store = HookStore::default();
        store.reload_with(None);
        assert_eq!(store.config(), AvroConfig::default());
        assert_eq!(store.config_version(), 1);
    }

    #[test]
    fn the_settings_file_drives_the_hook_store() {
        let dir = folder("settings");
        fs::write(
            dir.join(SETTINGS_FILE),
            r#"{"config": {"config_version": 7, "fixed_layouts": {"layout_id": "Bijoy Layout", "style": "old"}, "output": {"output_mode": "ansi"}}}"#,
        )
        .unwrap();
        let store = HookStore::default();
        store.reload_with(Some(dir.clone()));
        let config = store.config();
        assert_eq!(store.config_version(), 7);
        assert_eq!(config.fixed_layouts.layout_id, "Bijoy Layout");
        assert_eq!(config.output.output_mode, avro_config::OutputMode::Ansi);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_fixed_layout_config_reaches_the_hook_session() {
        let dir = folder("session");
        // Point at an explicit legacy Bijoy document so an installed studio
        // preset sharing the display name cannot change what this test loads.
        let layout_path = dir.join("legacy-bijoy.json");
        fs::write(
            &layout_path,
            avro_config::shipped_layout_document("Bijoy Layout").expect("legacy Bijoy is shipped"),
        )
        .unwrap();
        let root = serde_json::json!({
            "config": {
                "fixed_layouts": {
                    "layout_id": "Bijoy Layout",
                    "style": "old",
                    "custom_layout_path": layout_path.to_string_lossy()
                }
            }
        });
        fs::write(
            dir.join(SETTINGS_FILE),
            serde_json::to_string(&root).unwrap(),
        )
        .unwrap();
        let store = HookStore::default();
        store.reload_with(Some(dir.clone()));
        let layout = Layout::new(LayoutId::from(PHONETIC_LAYOUT_ID), "Avro Phonetic");
        let mut session = Session::new(layout).expect("session");
        store.apply_to(&mut session);
        assert!(!session.is_phonetic());
        assert_eq!(session.layout().as_str(), "Bijoy Layout");
        let _ = fs::remove_dir_all(&dir);
    }
}
