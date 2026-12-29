//! The Top Bar's remembered position (R-D46).
//!
//! Everything lives in the shell's settings file,
//! `%APPDATA%\Avro\settings.json`, under the `topbar` key:
//!
//! ```json
//! {"theme": "dark", "topbar": {"x": 1180, "y": 0}}
//! ```
//!
//! **Only that key is written, and inside it only the fields this module
//! owns.** A save reads the file, merges, and renames a temporary file over the
//! target, so a drag cannot delete the card's `theme` (R-D41) or anything a
//! later version added beside it. The retired `skin` and `skin_preference`
//! keys are removed on the next save: skins are gone and no code reads them.
//!
//! A missing file, a broken one, and a value of the wrong shape all mean "no
//! saved position", so a damaged settings file never stops the bar from opening
//! — it costs the remembered position, never the bar.
//!
//! The path is a parameter, not a constant, so a test never reads or writes the
//! real profile; [`settings_path`] is what the window uses.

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

/// VCL's `ScreenSnap` buffer from `uTopBar.dfm`: a dragged edge snaps when it is
/// strictly closer than 32 pixels to a screen work-area edge.
pub const SNAP_BUFFER: i32 = 32;

/// A monitor's work area, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkArea {
    /// Left edge.
    pub left: i32,
    /// Top edge.
    pub top: i32,
    /// Right edge (exclusive).
    pub right: i32,
    /// Bottom edge (exclusive).
    pub bottom: i32,
}

/// Where the bar lands when it is dragged to `wanted`.
///
/// Matches VCL's `ScreenSnap` with `SnapBuffer = 32` for a bar of `size` on
/// `area`:
///
/// * each bar edge strictly closer than 32 px to the matching work-area edge
///   snaps flush to that edge;
/// * the top edge is also a floor, so a drag above `0` clamps to `y = 0` even
///   when it is beyond the snap buffer (`FormMouseMove`'s XP snap workaround).
///
/// The comparison is strict: a 32 px gap stays put, matching Delphi's
/// `Abs(...) < SnapBuffer`.
#[must_use]
pub fn snap(wanted: BarPosition, size: (i32, i32), area: WorkArea) -> BarPosition {
    let (width, height) = size;
    let mut x = wanted.x;
    let mut y = if wanted.y < 0 { 0 } else { wanted.y };

    if (x - area.left).abs() < SNAP_BUFFER {
        x = area.left;
    } else if (x + width - area.right).abs() < SNAP_BUFFER {
        x = area.right - width;
    }

    if (y - area.top).abs() < SNAP_BUFFER {
        y = area.top;
    } else if (y + height - area.bottom).abs() < SNAP_BUFFER {
        y = area.bottom - height;
    }

    BarPosition { x, y }
}

/// The work area of the monitor nearest `wanted`.
#[must_use]
pub fn work_area_for(wanted: BarPosition, size: (i32, i32)) -> WorkArea {
    imp::work_area(wanted, size)
}

/// The primary screen width in physical pixels (`Screen.Width`).
#[must_use]
pub fn primary_screen_width() -> i32 {
    imp::primary_screen_width()
}

#[cfg(windows)]
mod imp {
    use super::{BarPosition, WorkArea};

    const MONITOR_DEFAULTTONEAREST: u32 = 2;
    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct MonitorInfo {
        cb_size: u32,
        monitor: Rect,
        work: Rect,
        flags: u32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MonitorFromRect(rect: *const Rect, flags: u32) -> isize;
        fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
    }

    pub(super) fn work_area(wanted: BarPosition, size: (i32, i32)) -> WorkArea {
        let rect = Rect {
            left: wanted.x,
            top: wanted.y,
            right: wanted.x + size.0,
            bottom: wanted.y + size.1,
        };
        // SAFETY: `rect` is a live RECT for this call.
        let monitor = unsafe { MonitorFromRect(&raw const rect, MONITOR_DEFAULTTONEAREST) };
        if monitor != 0 {
            let mut info = MonitorInfo {
                cb_size: u32::try_from(std::mem::size_of::<MonitorInfo>()).unwrap_or(40),
                monitor: Rect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                work: Rect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                flags: 0,
            };
            // SAFETY: `info` is a live MONITORINFO with cbSize set.
            if unsafe { GetMonitorInfoW(monitor, &raw mut info) } != 0 {
                return WorkArea {
                    left: info.work.left,
                    top: info.work.top,
                    right: info.work.right,
                    bottom: info.work.bottom,
                };
            }
        }
        // SAFETY: plain system-metric queries.
        let (width, height) =
            unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        WorkArea {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        }
    }

    pub(super) fn primary_screen_width() -> i32 {
        // SAFETY: plain system-metric query.
        unsafe { GetSystemMetrics(SM_CXSCREEN) }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{BarPosition, WorkArea};

    pub(super) fn work_area(_wanted: BarPosition, _size: (i32, i32)) -> WorkArea {
        WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        }
    }

    pub(super) fn primary_screen_width() -> i32 {
        1920
    }
}

/// The screen-space X the bar takes at startup.
///
/// `FormCreate` starts at the saved `TopBarPosX` and `FormShow` repairs it when
/// it would put the bar off the left or right edge of the primary screen:
/// `Left := Screen.Width - Width - 250`. The sentinel `1000000` (and a fresh
/// profile with no saved X) therefore lands at the right side of the screen,
/// exactly as the original does.
#[must_use]
pub fn startup_x(saved_x: Option<i32>, bar_width: i32, screen_width: i32) -> i32 {
    let valid = saved_x.filter(|x| *x >= 0 && *x + bar_width <= screen_width);
    valid.unwrap_or(screen_width - bar_width - 250)
}

/// Everything the bar remembers between runs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TopBarSettings {
    /// Where the bar was last dragged to; `None` means "wherever the system
    /// puts it", which is a fresh profile rather than a failure.
    pub position: Option<BarPosition>,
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
/// version does not own. The retired skin keys are the one exception: they are
/// removed, because nothing reads them any more. The write goes to a temporary
/// file and is renamed over the target, so a crash cannot leave half a settings
/// file behind.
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
        // would delete a field this build does not know about.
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
            // Purge the retired skin choice: a profile written before skins
            // were removed must not leave a key the bar no longer understands.
            topbar.remove("skin");
            topbar.remove("skin_preference");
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
    TopBarSettings { position }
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

    fn settings(position: Option<BarPosition>) -> TopBarSettings {
        TopBarSettings { position }
    }

    fn screen() -> WorkArea {
        WorkArea {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        }
    }

    #[test]
    fn the_top_edge_snaps_with_strict_32_pixels() {
        for y in [-400, -20, -1, 0, 1, 31] {
            let snapped = snap(BarPosition { x: 300, y }, (285, 30), screen());
            assert_eq!(snapped.y, 0, "y = {y} should snap");
            assert_eq!(snapped.x, 300);
        }
        for y in [32, 100] {
            let snapped = snap(BarPosition { x: 300, y }, (285, 30), screen());
            assert_eq!(snapped.y, y, "y = {y} is outside the strict buffer");
        }
    }

    #[test]
    fn the_left_edge_snaps_with_strict_32_pixels() {
        for x in [0, 1, 31] {
            assert_eq!(snap(BarPosition { x, y: 300 }, (285, 30), screen()).x, 0);
        }
        for x in [32, 100] {
            assert_eq!(snap(BarPosition { x, y: 300 }, (285, 30), screen()).x, x);
        }
    }

    #[test]
    fn the_right_and_bottom_edges_snap_flush() {
        // Right edge: target x is measured from the bar's right side.
        assert_eq!(
            snap(BarPosition { x: 1612, y: 300 }, (285, 30), screen()).x,
            1635
        );
        assert_eq!(
            snap(BarPosition { x: 1604, y: 300 }, (285, 30), screen()).x,
            1635
        );
        assert_eq!(
            snap(BarPosition { x: 1603, y: 300 }, (285, 30), screen()).x,
            1603
        );
        // Bottom edge: work area bottom is 1040, bar height 30 -> top 1010.
        for y in [979, 1010, 1018, 1019, 1030, 1041] {
            assert_eq!(
                snap(BarPosition { x: 300, y }, (285, 30), screen()).y,
                1010,
                "y = {y} should snap to the bottom"
            );
        }
        for y in [978, 1042] {
            assert_eq!(
                snap(BarPosition { x: 300, y }, (285, 30), screen()).y,
                y,
                "y = {y} is 32 px away and must stay"
            );
        }
    }

    #[test]
    fn a_snapped_position_is_already_snapped() {
        for y in -400..1100 {
            for x in [-50, 0, 7, 32, 1603, 1604, 1900, 2600] {
                let once = snap(BarPosition { x, y }, (285, 30), screen());
                assert_eq!(snap(once, (285, 30), screen()), once, "x = {x}, y = {y}");
            }
        }
    }

    #[test]
    fn startup_x_repairs_out_of_range_positions_like_form_show() {
        assert_eq!(startup_x(None, 285, 1920), 1385);
        assert_eq!(startup_x(Some(1_000_000), 285, 1920), 1385);
        assert_eq!(startup_x(Some(-1), 285, 1920), 1385);
        assert_eq!(startup_x(Some(0), 285, 1920), 0);
        assert_eq!(startup_x(Some(1635), 285, 1920), 1635);
        assert_eq!(startup_x(Some(1636), 285, 1920), 1385);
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

        save(&path, &settings(Some(BarPosition { x: 1180, y: 0 }))).expect("written");
        assert_eq!(load(&path).position, Some(BarPosition { x: 1180, y: 0 }));

        save(&path, &settings(Some(BarPosition { x: 40, y: 300 }))).expect("rewritten");
        assert_eq!(load(&path).position, Some(BarPosition { x: 40, y: 300 }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_drag_does_not_delete_other_keys() {
        let dir = folder("merge");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(
            &path,
            r#"{"theme": "dark", "topbar": {"x": 1180, "y": 0, "future": 1,
                "skin": "Default", "skin_preference": "auto"}}"#,
        )
        .unwrap();

        save(&path, &settings(Some(BarPosition { x: 1180, y: 0 }))).expect("written");

        let text = fs::read_to_string(&path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["theme"], "dark", "a key outside `topbar` is kept");
        assert_eq!(value["topbar"]["future"], 1, "a key inside it is kept too");
        assert_eq!(value["topbar"]["x"], 1180);
        assert!(
            value["topbar"].get("skin").is_none(),
            "the retired skin key is purged",
        );
        assert!(
            value["topbar"].get("skin_preference").is_none(),
            "the retired preference is purged",
        );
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
        ] {
            fs::write(&path, text).unwrap();
            assert_eq!(load(&path), TopBarSettings::default(), "{text}");
        }

        save(&path, &settings(Some(BarPosition { x: 5, y: 6 }))).unwrap();
        assert_eq!(load(&path).position, Some(BarPosition { x: 5, y: 6 }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_folder_is_created() {
        let dir = folder("create");
        let path = dir.join("nested").join("settings.json");
        save(&path, &settings(Some(BarPosition { x: 1, y: 2 }))).expect("the folder is made");
        assert_eq!(load(&path).position, Some(BarPosition { x: 1, y: 2 }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clearing_the_position_removes_only_its_own_keys() {
        let dir = folder("clear");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        save(&path, &settings(Some(BarPosition { x: 3, y: 4 }))).unwrap();
        save(&path, &settings(None)).expect("cleared");
        let text = fs::read_to_string(&path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(value["topbar"].get("x").is_none());
        assert!(value["topbar"].get("y").is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
