//! Where the Top Bar was the last time the user dragged it (R-D46).
//!
//! The position lives in the shell's settings file, `%APPDATA%\Avro\settings.json`,
//! under the `topbar` key:
//!
//! ```json
//! {"theme": "dark", "topbar": {"x": 1180, "y": 0}}
//! ```
//!
//! Only this key is written: every other key in the file is read back and kept,
//! so saving the bar cannot drop the card's theme (R-D41). A missing file, a
//! broken one and a value of the wrong shape all mean "no saved position", so a
//! damaged settings file never stops the bar from opening.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A screen position, in physical pixels, as Windows reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarPosition {
    /// Distance from the left edge of the virtual screen.
    pub x: i32,
    /// Distance from the top edge of the virtual screen.
    pub y: i32,
}

/// The key the bar's position is stored under in the settings file.
const KEY: &str = "topbar";

/// The shell's settings file: `%APPDATA%\Avro\settings.json`.
///
/// `None` means the profile has no roaming folder, and then the bar simply has
/// no position to remember.
#[must_use]
pub fn settings_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("Avro").join("settings.json"))
}

/// The position stored in `path`, if the file has one this version can read.
#[must_use]
pub fn load(path: &Path) -> Option<BarPosition> {
    let text = fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    position_in(&value)
}

/// Writes `position` under the `topbar` key of `path`.
///
/// Every other key in the file stays as it is. The write goes to a temporary
/// file and is renamed over the target, so a crash cannot leave half a settings
/// file behind.
///
/// # Errors
///
/// [`io::Error`] when the folder or the file cannot be written.
pub fn save(path: &Path, position: BarPosition) -> io::Result<()> {
    let mut value = fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new()));

    if let Some(object) = value.as_object_mut() {
        object.insert(
            KEY.to_owned(),
            serde_json::json!({ "x": position.x, "y": position.y }),
        );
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

/// The position in a parsed settings object.
fn position_in(value: &serde_json::Value) -> Option<BarPosition> {
    let entry = value.get(KEY)?;
    let x = i32::try_from(entry.get("x")?.as_i64()?).ok()?;
    let y = i32::try_from(entry.get("y")?.as_i64()?).ok()?;
    Some(BarPosition { x, y })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder that starts empty.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("avro-bar-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_position_survives_a_save_and_a_load() {
        let dir = folder("round-trip");
        let path = dir.join("settings.json");
        assert_eq!(load(&path), None, "no file, no position");

        save(&path, BarPosition { x: 1180, y: 0 }).expect("the file is written");
        assert_eq!(load(&path), Some(BarPosition { x: 1180, y: 0 }));

        // Moving the bar again replaces the same key.
        save(&path, BarPosition { x: 40, y: 300 }).expect("the file is rewritten");
        assert_eq!(load(&path), Some(BarPosition { x: 40, y: 300 }));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_the_position_keeps_the_other_settings() {
        // R-D41: `settings.json` also holds the card's theme. Writing the bar's
        // position must not drop it.
        let dir = folder("merge");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(&path, r#"{"theme": "dark", "future": true}"#).unwrap();

        save(&path, BarPosition { x: 7, y: 9 }).unwrap();

        let text = fs::read_to_string(&path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["theme"], "dark");
        assert_eq!(value["future"], true);
        assert_eq!(load(&path), Some(BarPosition { x: 7, y: 9 }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_settings_file_reads_as_no_position_and_is_repaired() {
        let dir = folder("broken");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");

        for text in [
            "not json",
            "[]",
            r#"{"topbar": "left"}"#,
            r#"{"topbar": {"x": "a", "y": 1}}"#,
        ] {
            fs::write(&path, text).unwrap();
            assert_eq!(load(&path), None, "{text}");
        }

        // A write replaces the broken content with a valid object.
        save(&path, BarPosition { x: 5, y: 6 }).unwrap();
        assert_eq!(load(&path), Some(BarPosition { x: 5, y: 6 }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_folder_is_created() {
        let dir = folder("create");
        let path = dir.join("nested").join("settings.json");
        save(&path, BarPosition { x: 1, y: 2 }).expect("the folder is made");
        assert_eq!(load(&path), Some(BarPosition { x: 1, y: 2 }));
        let _ = fs::remove_dir_all(&dir);
    }
}
