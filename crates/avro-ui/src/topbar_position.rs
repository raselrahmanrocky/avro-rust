//! The Top Bar's settings: where it sits, which skin it shows and how that skin
//! was chosen (R-D46, R-D47).
//!
//! Everything lives in the shell's settings file,
//! `%APPDATA%\Avro\settings.json`, under the `topbar` key:
//!
//! ```json
//! {"theme": "dark", "topbar": {"x": 1180, "y": 0, "skin": "Default",
//!                              "skin_preference": "auto"}}
//! ```
//!
//! **Only that key is written, and inside it only the four fields this module
//! owns.** A save reads the file, merges, and renames a temporary file over the
//! target, so:
//!
//! * a drag cannot delete the skin choice;
//! * choosing a skin cannot delete the position;
//! * neither can delete the card's `theme` (R-D41) or anything a later version
//!   added beside it.
//!
//! A missing file, a broken one, and a value of the wrong shape all mean "no
//! saved settings", so a damaged settings file never stops the bar from opening
//! — it costs the remembered position and skin, never the bar.
//!
//! The path is a parameter, not a constant, so a test never reads or writes the
//! real profile; [`settings_path`] is what the window uses.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::skin::SkinPreference;

/// A screen position, in physical pixels, as Windows reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarPosition {
    /// Distance from the left edge of the virtual screen.
    pub x: i32,
    /// Distance from the top edge of the virtual screen.
    pub y: i32,
}

/// How close the bar has to come to the top edge before it docks there.
///
/// The original has no such number: it stores only `TopBarPosX` and its window
/// measured `y = 0`, so its vertical axis is a lock rather than a magnet
/// (`docs/REVERSE_ENGINEERING.md` §2). A free-floating bar is this project's
/// addition, and 20 px is the distance a user reads as "it wants to dock".
pub const SNAP_DISTANCE: i32 = 20;

/// Where the bar lands when it is dragged to `wanted`.
///
/// Two rules, both from the original's behaviour rather than invented:
///
/// * **The top edge is magnetic.** A position at the edge, or within
///   [`SNAP_DISTANCE`] below it, docks at `y = 0`. That is the whole of the
///   original's vertical freedom, so a user who drags towards the top expects
///   the bar to end up flush.
/// * **The top edge is a floor.** A drag cannot put the bar above the screen,
///   which is why everything above the edge docks rather than staying there.
///   One rule covers both: anything at or above the edge is at `y = 0`.
///
/// Horizontal position is left alone: the original's bar can sit anywhere along
/// the top edge, and this function has no way to learn the screen's width.
#[must_use]
pub fn snap(wanted: BarPosition) -> BarPosition {
    let y = if is_docking(wanted) { 0 } else { wanted.y };
    BarPosition { x: wanted.x, y }
}

/// Whether `wanted` is close enough to the top edge to dock there.
///
/// The bar draws its own "docking" hint from this, so the answer the window
/// shows and the position a released drag takes cannot disagree.
#[must_use]
pub fn is_docking(wanted: BarPosition) -> bool {
    // At or above the edge counts, because the floor puts the bar there
    // anyway; below it only the reach counts.
    wanted.y <= SNAP_DISTANCE
}

/// Everything the bar remembers between runs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TopBarSettings {
    /// Where the bar was last dragged to; `None` means "wherever the system
    /// puts it", which is a fresh profile rather than a failure.
    pub position: Option<BarPosition>,
    /// The **file stem** of the chosen skin.
    ///
    /// A stem, never a display name: `Avro Vista` and `Avro Vista 2` both call
    /// themselves `Avro Vista`, so a display name would name two files
    /// (`docs/SKIN_FORMAT.md` §7.1). `None` means the built-in bar, with no
    /// notice — an unset choice is not an error.
    pub skin: Option<String>,
    /// Which format to prefer when both exist for that id.
    pub preference: SkinPreference,
}

/// The key everything is stored under.
const KEY: &str = "topbar";

/// The shell's settings file: `%APPDATA%\Avro\settings.json`.
///
/// `None` means the profile has no roaming folder, and then the bar simply has
/// no settings to remember.
#[must_use]
pub fn settings_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .map(|dir| dir.join("Avro").join("settings.json"))
}

/// The settings stored in `path`, or the defaults.
///
/// A missing file, a file that is not JSON, a `topbar` value that is not an
/// object, and a field of the wrong shape each cost only that field.
#[must_use]
pub fn load(path: &Path) -> TopBarSettings {
    let Ok(text) = fs::read_to_string(path) else {
        return TopBarSettings::default();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return TopBarSettings::default();
    };
    settings_in(&value)
}

/// Writes `settings` into `path`, merging with what is already there.
///
/// Every key outside `topbar` is kept, and so is every key inside it that this
/// version does not own. The write goes to a temporary file and is renamed over
/// the target, so a crash cannot leave half a settings file behind.
///
/// # Errors
///
/// [`io::Error`] when the folder or the file cannot be written.
pub fn save(path: &Path, settings: &TopBarSettings) -> io::Result<()> {
    let mut value = fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new()));

    if !value.is_object() {
        value = serde_json::Value::Object(serde_json::Map::new());
    }
    if let Some(root) = value.as_object_mut() {
        // Read the existing `topbar` object and edit it in place: replacing it
        // would delete a field this build does not know about, and — the reason
        // this function exists — would delete the skin when the user drags.
        let entry = root
            .entry(KEY.to_owned())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if !entry.is_object() {
            *entry = serde_json::Value::Object(serde_json::Map::new());
        }
        if let Some(topbar) = entry.as_object_mut() {
            match settings.position {
                Some(position) => {
                    topbar.insert(String::from("x"), serde_json::json!(position.x));
                    topbar.insert(String::from("y"), serde_json::json!(position.y));
                }
                None => {
                    topbar.remove("x");
                    topbar.remove("y");
                }
            }
            match settings.skin.as_deref() {
                Some(skin) => {
                    topbar.insert(String::from("skin"), serde_json::json!(skin));
                }
                None => {
                    topbar.remove("skin");
                }
            }
            topbar.insert(
                String::from("skin_preference"),
                serde_json::json!(settings.preference.as_str()),
            );
        }
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut text = serde_json::to_string_pretty(&value).map_err(io::Error::other)?;
    text.push('\n');
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, text)?;
    fs::rename(&temp, path)
}

/// The settings in a parsed file.
fn settings_in(value: &serde_json::Value) -> TopBarSettings {
    let Some(entry) = value.get(KEY) else {
        return TopBarSettings::default();
    };
    if !entry.is_object() {
        return TopBarSettings::default();
    }
    let position = match (entry.get("x"), entry.get("y")) {
        (Some(x), Some(y)) => match (x.as_i64(), y.as_i64()) {
            (Some(x), Some(y)) => i32::try_from(x)
                .ok()
                .zip(i32::try_from(y).ok())
                .map(|(x, y)| BarPosition { x, y }),
            _ => None,
        },
        _ => None,
    };
    let skin = entry
        .get("skin")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|stem| !stem.is_empty())
        .map(str::to_owned);
    // An unknown value is `auto`, not an error: the file is edited by hand as
    // often as by this program, and a preference must never stop the bar.
    let preference = entry
        .get("skin_preference")
        .and_then(serde_json::Value::as_str)
        .map_or_else(Default::default, SkinPreference::parse);
    TopBarSettings {
        position,
        skin,
        preference,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder that starts empty and is removed by the test that made it.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("avro-bar-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn settings(position: Option<BarPosition>, skin: Option<&str>) -> TopBarSettings {
        TopBarSettings {
            position,
            skin: skin.map(str::to_owned),
            preference: SkinPreference::Auto,
        }
    }

    #[test]
    fn a_drag_near_the_top_edge_docks_flush() {
        // The magnet: every position at the edge or within the reach below it
        // becomes y = 0, and one pixel beyond the reach stays where it was.
        for y in [-400, -20, -7, -1, 0, 1, 7, 20] {
            let snapped = snap(BarPosition { x: 300, y });
            assert_eq!(snapped.y, 0, "y = {y} should dock");
            assert_eq!(snapped.x, 300, "docking must not move the bar sideways");
        }
        for y in [21, 100] {
            let snapped = snap(BarPosition { x: 300, y });
            assert_eq!(snapped.y, y, "y = {y} is out of reach");
        }
    }

    #[test]
    fn the_top_edge_is_a_floor_even_far_away() {
        // The bar never leaves the screen: the original cannot render a bar
        // above the top edge, so anything above it lands on it.
        assert_eq!(snap(BarPosition { x: 5, y: -400 }).y, 0);
        // Below the edge it keeps its own height.
        assert_eq!(snap(BarPosition { x: 5, y: 400 }).y, 400);
    }

    #[test]
    fn the_docking_hint_and_the_drop_agree() {
        // The window draws its hint from `is_docking` and a release takes
        // `snap`, so the two must answer the same question the same way.
        for y in -30..30 {
            let wanted = BarPosition { x: 12, y };
            let docks = is_docking(wanted);
            assert_eq!(docks, snap(wanted).y == 0, "y = {y}");
        }
    }

    #[test]
    fn a_snapped_position_is_already_snapped() {
        // Applying the magnet twice must not move the bar: a saved position is
        // re-snapped on restore, and a second pass cannot drift it.
        for y in -400..400 {
            let once = snap(BarPosition { x: 7, y });
            assert_eq!(snap(once), once, "y = {y}");
        }
    }

    #[test]
    fn a_position_survives_a_save_and_a_load() {
        let dir = folder("round-trip");
        let path = dir.join("settings.json");
        assert_eq!(
            load(&path),
            TopBarSettings::default(),
            "no file, no settings"
        );

        save(&path, &settings(Some(BarPosition { x: 1180, y: 0 }), None)).expect("written");
        assert_eq!(load(&path).position, Some(BarPosition { x: 1180, y: 0 }));

        save(&path, &settings(Some(BarPosition { x: 40, y: 300 }), None)).expect("rewritten");
        assert_eq!(load(&path).position, Some(BarPosition { x: 40, y: 300 }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_skin_survives_and_a_drag_does_not_delete_it() {
        // The defect this merge exists to prevent: saving the position used to
        // replace the whole `topbar` object, so one drag lost the skin choice.
        let dir = folder("drag-keeps-skin");
        let path = dir.join("settings.json");
        save(
            &path,
            &settings(Some(BarPosition { x: 1, y: 2 }), Some("Default (Classic)")),
        )
        .expect("written");

        // The user drags the bar: only the position is new.
        let mut moved = load(&path);
        moved.position = Some(BarPosition { x: 9, y: 9 });
        save(&path, &moved).expect("rewritten");

        let back = load(&path);
        assert_eq!(back.position, Some(BarPosition { x: 9, y: 9 }));
        assert_eq!(
            back.skin.as_deref(),
            Some("Default (Classic)"),
            "dragging must not delete the skin",
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn choosing_a_skin_does_not_delete_the_position_or_the_theme() {
        let dir = folder("skin-keeps-theme");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(
            &path,
            r#"{"theme": "dark", "topbar": {"x": 1180, "y": 0, "future": 1}}"#,
        )
        .unwrap();

        save(
            &path,
            &settings(Some(BarPosition { x: 1180, y: 0 }), Some("Default")),
        )
        .expect("written");

        let text = fs::read_to_string(&path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["theme"], "dark", "a key outside `topbar` is kept");
        assert_eq!(value["topbar"]["future"], 1, "a key inside it is kept too");
        assert_eq!(value["topbar"]["x"], 1180);
        assert_eq!(value["topbar"]["skin"], "Default");
        assert_eq!(value["topbar"]["skin_preference"], "auto");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unknown_preference_reads_as_auto() {
        let dir = folder("preference");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        for (text, expected) in [
            (
                r#"{"topbar": {"skin_preference": "vector"}}"#,
                SkinPreference::Vector,
            ),
            (
                r#"{"topbar": {"skin_preference": "classic"}}"#,
                SkinPreference::Classic,
            ),
            (
                r#"{"topbar": {"skin_preference": "Classic"}}"#,
                SkinPreference::Classic,
            ),
            (
                r#"{"topbar": {"skin_preference": "future"}}"#,
                SkinPreference::Auto,
            ),
            (
                r#"{"topbar": {"skin_preference": 7}}"#,
                SkinPreference::Auto,
            ),
            (r#"{"topbar": {}}"#, SkinPreference::Auto),
        ] {
            fs::write(&path, text).unwrap();
            assert_eq!(load(&path).preference, expected, "{text}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_settings_file_reads_as_defaults_and_is_repaired() {
        let dir = folder("broken");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        for text in [
            "not json",
            "[]",
            r#"{"topbar": "left"}"#,
            r#"{"topbar": {"x": "a", "y": 1}}"#,
            r#"{"topbar": {"skin": 7}}"#,
        ] {
            fs::write(&path, text).unwrap();
            assert_eq!(load(&path), TopBarSettings::default(), "{text}");
        }

        save(&path, &settings(Some(BarPosition { x: 5, y: 6 }), None)).unwrap();
        assert_eq!(load(&path).position, Some(BarPosition { x: 5, y: 6 }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_absent_skin_means_the_built_in_bar() {
        let dir = folder("absent-skin");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"topbar": {"x": 1, "y": 2}}"#).unwrap();
        let settings = load(&path);
        assert_eq!(settings.skin, None, "nothing chosen is not an error");
        assert_eq!(settings.position, Some(BarPosition { x: 1, y: 2 }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_folder_is_created() {
        let dir = folder("create");
        let path = dir.join("nested").join("settings.json");
        save(&path, &settings(Some(BarPosition { x: 1, y: 2 }), None)).expect("the folder is made");
        assert_eq!(load(&path).position, Some(BarPosition { x: 1, y: 2 }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clearing_the_choice_removes_only_its_own_keys() {
        let dir = folder("clear");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        save(
            &path,
            &settings(Some(BarPosition { x: 3, y: 4 }), Some("Default")),
        )
        .unwrap();
        save(&path, &settings(None, None)).expect("cleared");
        let text = fs::read_to_string(&path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(value["topbar"].get("x").is_none());
        assert!(value["topbar"].get("skin").is_none());
        assert_eq!(
            value["topbar"]["skin_preference"], "auto",
            "the preference always has a value",
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
