//! Where skins live, and listing them (`docs/SKIN_FORMAT.md` §7.2).
//!
//! Three places, in this order: the user's own directory, the legacy install
//! directory (read only), and the skin compiled into the binary (Phase 6). A
//! test never touches the real directories — [`scan_report`] takes the directory
//! as an argument, and only [`discover`] reads the environment — so the listing
//! rules are covered on any machine.
//!
//! The listing rules are deliberately dull. A skin is a **regular file** with the
//! `.avroskin` extension; subdirectories, other extensions and entries that
//! vanish between listing and reading are skipped. A file that is not a skin is
//! *not* skipped silently, though: it comes back as a [`SkinProblem`], so the
//! picker can say "this one is broken" instead of pretending the file is not
//! there. A clean directory reports nothing at all.
//!
//! The display name is read here as well, because a picker needs a label before
//! it loads anything: parsing twelve files to draw a menu would be wasteful, and
//! the name is one element. That is the only XML this module reads; validation
//! and rendering belong to the format readers.

use std::fs;
use std::path::{Path, PathBuf};

use crate::skin::{
    AVRO_NAMESPACE, MAX_SKIN_BYTES, SKIN_EXTENSION, ScanReport, SkinEntry, SkinError, SkinFormat,
    SkinId, SkinProblem, sniff,
};

/// The user's own skin directory: `%APPDATA%\Avro\skins`.
///
/// `None` when the profile has no roaming folder, which is then simply a machine
/// with no user skins. The directory is not created here: scanning a path that
/// does not exist is a clean, empty scan, and creating a folder is a side effect
/// only an install action should have ([`ensure_user_skin_dir`]).
#[must_use]
pub fn user_skin_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .map(|dir| dir.join("Avro").join("skins"))
}

/// The skin directory of an installed Avro Keyboard:
/// `%PROGRAMDATA%\Avro Keyboard\Skin`.
///
/// It is the legacy install location, read only: the eleven shipped skins live
/// there on a machine that has the original Avro Keyboard installed, and this
/// project never writes into another product's folder. It keeps its historical
/// singular `Skin`, which is the name the installer created.
#[must_use]
pub fn install_skin_dir() -> Option<PathBuf> {
    std::env::var_os("PROGRAMDATA")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .map(|dir| dir.join("Avro Keyboard").join("Skin"))
}

/// Creates the user's skin directory if it is missing and answers where it is.
///
/// This is the one function that has a side effect, and it exists so an
/// "install a skin" action has somewhere to put the file. Scanning does not need
/// it: a missing directory scans as empty.
///
/// # Errors
///
/// [`std::io::Error`] when the folder cannot be created.
pub fn ensure_user_skin_dir() -> std::io::Result<Option<PathBuf>> {
    let Some(dir) = user_skin_dir() else {
        return Ok(None);
    };
    fs::create_dir_all(&dir)?;
    Ok(Some(dir))
}

/// The directories a skin is looked for in, most important first.
///
/// The paths are returned whether or not they exist: a caller that wants to show
/// the user where skins go needs the path, and a caller that scans does not mind
/// an empty directory. The embedded skin is not a directory and is not here;
/// Phase 6 adds it as a final, infallible entry.
#[must_use]
pub fn search_paths() -> Vec<PathBuf> {
    // `AVRO_SKIN_DIR` is a harness seam: it makes one directory the whole skin
    // world, so a test or a demo can point the bar at a folder in `%TEMP%`
    // instead of the real profile. It is not a preference and is never written.
    if let Some(dir) = std::env::var_os("AVRO_SKIN_DIR").filter(|value| !value.is_empty()) {
        return vec![PathBuf::from(dir)];
    }
    [user_skin_dir(), install_skin_dir()]
        .into_iter()
        .flatten()
        .collect()
}

/// The skins in one directory, in a deterministic order.
///
/// A convenience for the many callers that only want the list; the problems are
/// available from [`scan_report`], which is what the skin picker and `skin check`
/// should use.
#[must_use]
pub fn scan(dir: &Path) -> Vec<SkinEntry> {
    scan_report(dir).entries
}

/// The skins in one directory, and the `.avroskin` files that are not skins.
///
/// A missing or unreadable directory is not an error: a machine without the
/// original Avro Keyboard has no install directory, and that is the normal case
/// rather than a fault. Only a directory that exists and cannot be listed
/// produces a problem — with the directory itself as its path, because there is
/// no file to blame.
///
/// The entries are sorted by id, then format, and the problems by path, so two
/// runs over the same folder report the same rows in the same order — the
/// filesystem's own listing order is not part of the contract.
#[must_use]
pub fn scan_report(dir: &Path) -> ScanReport {
    let mut report = ScanReport::default();
    let listing = match fs::read_dir(dir) {
        Ok(listing) => listing,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return report,
        Err(error) => {
            report.problems.push(SkinProblem {
                path: dir.to_path_buf(),
                error: SkinError::Io(error.to_string()),
            });
            return report;
        }
    };

    let mut files = Vec::new();
    for item in listing {
        let item = match item {
            Ok(item) => item,
            Err(error) => {
                report.problems.push(SkinProblem {
                    path: dir.to_path_buf(),
                    error: SkinError::Io(error.to_string()),
                });
                continue;
            }
        };
        let path = item.path();
        if !is_skin_file(&path) {
            continue;
        }
        match item.file_type() {
            Ok(kind) if kind.is_file() => files.push(path),
            // A subdirectory or a link named `x.avroskin` is not a skin file.
            Ok(_) => {}
            Err(error) => report.problems.push(SkinProblem {
                path,
                error: SkinError::Io(error.to_string()),
            }),
        }
    }

    files.sort();
    for path in files {
        match read_entry(&path) {
            Ok(entry) => report.entries.push(entry),
            Err(error) => report.problems.push(SkinProblem { path, error }),
        }
    }
    report
        .entries
        .sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.format.cmp(&b.format)));
    report.problems.sort_by(|a, b| a.path.cmp(&b.path));
    report
}

/// Every skin in every search directory, with the earlier directory winning.
///
/// Precedence is per `(id, format)`: a user who copies `Default.avroskin` into
/// their own folder gets their copy, while an installed `Default (Classic)`
/// still appears beside it, because the two are different skins in different
/// formats and neither should disappear (`docs/SKIN_FORMAT.md` §7.1).
#[must_use]
pub fn discover() -> ScanReport {
    merge(search_paths().into_iter().map(|dir| scan_report(&dir)))
}

/// Merges scans given in precedence order.
fn merge(reports: impl IntoIterator<Item = ScanReport>) -> ScanReport {
    let mut merged = ScanReport::default();
    for report in reports {
        merged.problems.extend(report.problems);
        for entry in report.entries {
            let shadowed = merged
                .entries
                .iter()
                .any(|seen| seen.id == entry.id && seen.format == entry.format);
            if !shadowed {
                merged.entries.push(entry);
            }
        }
    }
    merged
        .entries
        .sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.format.cmp(&b.format)));
    merged
}

/// One file on disk, or the reason it is not a usable skin.
fn read_entry(path: &Path) -> Result<SkinEntry, SkinError> {
    // The length is checked before the file is read: a mistyped path that lands
    // on a video file must cost one `stat`, not one `read`.
    let length = fs::metadata(path)
        .map_err(|error| SkinError::Io(error.to_string()))?
        .len();
    let length = usize::try_from(length).unwrap_or(usize::MAX);
    if length > MAX_SKIN_BYTES {
        return Err(SkinError::TooLarge {
            bytes: length,
            limit: MAX_SKIN_BYTES,
        });
    }
    let bytes = fs::read(path).map_err(|error| SkinError::Io(error.to_string()))?;
    let format = sniff(&bytes)?;
    let id = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(SkinEntry {
        id: SkinId::new(id),
        path: path.to_path_buf(),
        format,
        name: display_name(&bytes, format),
    })
}

/// Whether `path` has the skin extension, in any case.
///
/// Windows users rename extensions; refusing `Thing.AVROSKIN` would be a rule
/// about a string, not about a file. The id keeps whatever case the name has,
/// because the id is the file's identity.
fn is_skin_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(SKIN_EXTENSION))
}

/// The display name inside the file, if it has a non-empty one.
///
/// The legacy format keeps it in `<SkinName>`, the vector one in
/// `<avro:name>` under the manifest. Both may be absent or empty, and then the
/// answer is `None` so the caller shows the id — the shipped files prove the
/// difference matters: `Avro Vista 2.avroskin` says `Avro Vista`, and a picker
/// showing the stem would invent a name the author did not choose.
///
/// CDATA is taken literally, as XML requires: `Avro Classic`'s comment contains
/// the four characters `&amp;` inside its CDATA, and a reader that unescaped
/// them would show a different string than the file does.
fn display_name(bytes: &[u8], format: SkinFormat) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    // The default options refuse a DTD, which `sniff` has already rejected.
    let document = roxmltree::Document::parse_with_options(text, Default::default()).ok()?;
    let root = document.root_element();
    let node = match format {
        SkinFormat::LegacyV5 => root
            .children()
            .find(|child| child.is_element() && child.tag_name().name() == "SkinName"),
        SkinFormat::Vector => root
            .children()
            .find(|child| child.is_element() && child.tag_name().name() == "metadata")
            .and_then(|metadata| {
                metadata.children().find(|child| {
                    child.is_element()
                        && child.tag_name().name() == "skin"
                        && child.tag_name().namespace() == Some(AVRO_NAMESPACE)
                })
            })
            .and_then(|manifest| {
                manifest
                    .children()
                    .find(|child| child.is_element() && child.tag_name().name() == "name")
            }),
    }?;
    let name = node.text().unwrap_or_default().trim();
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VECTOR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
  <metadata>
    <avro:skin xmlns:avro="urn:avro:skin" format="svg" version="1">
      <avro:name>Default</avro:name>
    </avro:skin>
  </metadata>
</svg>"#;

    const VECTOR_UNNAMED: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
  <metadata>
    <avro:skin xmlns:avro="urn:avro:skin" format="svg" version="1"/>
  </metadata>
</svg>"#;

    const LEGACY: &str = r#"<Layout><AvroKeyboardVersion>5</AvroKeyboardVersion><SkinName><![CDATA[Avro Vista]]></SkinName></Layout>"#;

    const LEGACY_UNNAMED: &str =
        r#"<Layout><AvroKeyboardVersion>5</AvroKeyboardVersion><SkinName></SkinName></Layout>"#;

    /// A folder that starts empty and is removed by the test that made it.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("avro-skins-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("the test folder is made");
        dir
    }

    fn write(dir: &Path, name: &str, body: &str) {
        fs::write(dir.join(name), body).expect("the fixture is written");
    }

    #[test]
    fn a_scan_lists_the_skins_and_skips_everything_that_is_not_one() {
        let dir = folder("list");
        write(&dir, "Default.avroskin", VECTOR);
        write(&dir, "Default (Classic).avroskin", LEGACY);
        write(&dir, "notes.txt", "not a skin");
        write(&dir, "art.png", "not a skin either");
        write(&dir, "Broken.avroskin", "not xml at all");
        // A folder named like a skin is not a skin, and is not descended into.
        let nested = dir.join("nested.avroskin");
        fs::create_dir_all(&nested).expect("a folder named like a skin");
        fs::write(nested.join("Inner.avroskin"), VECTOR).expect("a skin inside the folder");

        let report = scan_report(&dir);

        let ids: Vec<_> = report
            .entries
            .iter()
            .map(|entry| (entry.id.to_string(), entry.format))
            .collect();
        assert_eq!(
            ids,
            vec![
                (String::from("Default"), SkinFormat::Vector),
                (String::from("Default (Classic)"), SkinFormat::LegacyV5),
            ],
            "sorted by id, and one entry per file",
        );
        assert_eq!(
            report.problems.len(),
            1,
            "only the broken .avroskin is a problem: {:?}",
            report.problems,
        );
        assert_eq!(report.problems[0].error, SkinError::NotASkin);
        assert!(report.problems[0].path.ends_with("Broken.avroskin"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_clean_folder_reports_nothing() {
        let dir = folder("clean");
        write(&dir, "Default.avroskin", VECTOR);
        let report = scan_report(&dir);
        assert_eq!(report.entries.len(), 1);
        assert!(report.problems.is_empty());
        assert!(!report.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_folder_is_an_empty_scan_not_a_failure() {
        let dir = std::env::temp_dir().join(format!("avro-skins-{}-absent", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let report = scan_report(&dir);
        assert!(report.is_empty());
        assert!(report.entries.is_empty());
        assert!(report.problems.is_empty());
        assert_eq!(scan(&dir), Vec::new());
    }

    #[test]
    fn the_extension_is_matched_whatever_its_case() {
        let dir = folder("case");
        write(&dir, "Thing.AVROSKIN", LEGACY);
        let report = scan_report(&dir);
        assert_eq!(report.entries.len(), 1);
        assert_eq!(report.entries[0].id.as_str(), "Thing");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_id_is_the_file_stem_and_the_name_comes_from_inside_the_file() {
        let dir = folder("names");
        write(&dir, "Avro Vista 2.avroskin", LEGACY);
        write(&dir, "Default.avroskin", VECTOR);
        write(&dir, "Plain.avroskin", VECTOR_UNNAMED);
        write(&dir, "Nameless.avroskin", LEGACY_UNNAMED);

        let report = scan_report(&dir);
        let by_id: Vec<_> = report
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.id.to_string(),
                    entry.name.clone(),
                    entry.display_name(),
                )
            })
            .collect();
        assert_eq!(
            by_id,
            vec![
                // The stem says "2" and the file says "Avro Vista": the file wins.
                (
                    String::from("Avro Vista 2"),
                    Some(String::from("Avro Vista")),
                    "Avro Vista"
                ),
                (
                    String::from("Default"),
                    Some(String::from("Default")),
                    "Default"
                ),
                (String::from("Nameless"), None, "Nameless"),
                (String::from("Plain"), None, "Plain"),
            ],
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cdata_name_is_taken_literally() {
        let dir = folder("cdata");
        write(
            &dir,
            "Classic.avroskin",
            r#"<Layout><AvroKeyboardVersion>5</AvroKeyboardVersion><SkinName><![CDATA[iTunes &amp; WMP]]></SkinName></Layout>"#,
        );
        let report = scan_report(&dir);
        assert_eq!(
            report.entries[0].name.as_deref(),
            Some("iTunes &amp; WMP"),
            "CDATA carries the entity text, undecoded",
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plain_svg_is_a_problem_not_a_skin() {
        let dir = folder("plain-svg");
        write(
            &dir,
            "Drawing.avroskin",
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>"#,
        );
        let report = scan_report(&dir);
        assert!(
            report.entries.is_empty(),
            "an SVG without a manifest is not a skin"
        );
        assert_eq!(report.problems.len(), 1);
        assert_eq!(report.problems[0].error, SkinError::MissingManifest);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_skin_rooted_v5_file_is_listed_like_any_other_shipped_skin() {
        // Measured: the four `Avro Flat` files have a `<Skin>` root and version
        // 5. They are not "v4" to the original, and they must not be here.
        let dir = folder("skin-root");
        write(
            &dir,
            "Avro Flat (Red).avroskin",
            r#"<Skin><AvroKeyboardVersion>5</AvroKeyboardVersion><SkinName><![CDATA[Avro Flat (Red)]]></SkinName></Skin>"#,
        );
        let report = scan_report(&dir);
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert_eq!(report.entries.len(), 1);
        assert_eq!(report.entries[0].format, SkinFormat::LegacyV5);
        assert_eq!(report.entries[0].name.as_deref(), Some("Avro Flat (Red)"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_user_directory_has_the_shape_a_scan_expects() {
        // The branch itself is environment-driven, and mutating `APPDATA` in a
        // parallel test suite is not an option, so this pins the two things that
        // can be pinned: the path shape, and that a folder of that shape scans.
        if let Some(dir) = user_skin_dir() {
            let tail: Vec<String> = dir
                .components()
                .rev()
                .take(2)
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            assert_eq!(tail, vec![String::from("skins"), String::from("Avro")]);
        }

        let root = folder("user-shape");
        let dir = root.join("Avro").join("skins");
        fs::create_dir_all(&dir).expect("the folder is made");
        write(&dir, "Default.avroskin", VECTOR);
        let report = scan_report(&dir);
        assert_eq!(
            report.entries.len(),
            1,
            "a folder of that shape is a skins folder"
        );
        assert_eq!(report.entries[0].id.as_str(), "Default");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_over_the_limit_is_a_problem_not_a_skin() {
        let dir = folder("too-big");
        let path = dir.join("Huge.avroskin");
        let bytes = vec![b' '; MAX_SKIN_BYTES + 1];
        fs::write(&path, bytes).expect("the fixture is written");
        let report = scan_report(&dir);
        assert!(report.entries.is_empty());
        assert!(matches!(
            report.problems[0].error,
            SkinError::TooLarge { .. }
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_earlier_directory_shadows_the_same_id_and_format_only() {
        let first = folder("user");
        let second = folder("install");
        write(&first, "Default.avroskin", VECTOR);
        write(&second, "Default.avroskin", VECTOR);
        write(&second, "Default (Classic).avroskin", LEGACY);
        write(&second, "Only Installed.avroskin", LEGACY);

        let merged = merge([scan_report(&first), scan_report(&second)]);

        let listed: Vec<_> = merged
            .entries
            .iter()
            .map(|entry| (entry.id.to_string(), entry.format, entry.path.clone()))
            .collect();
        assert_eq!(listed.len(), 3, "{listed:?}");
        let default = &listed[0];
        assert_eq!(default.0, "Default");
        assert_eq!(default.1, SkinFormat::Vector);
        assert_eq!(
            default.2,
            first.join("Default.avroskin"),
            "the user's copy wins",
        );
        assert!(
            listed.iter().any(|entry| entry.0 == "Default (Classic)"),
            "the other format is not shadowed",
        );
        assert!(listed.iter().any(|entry| entry.0 == "Only Installed"));

        let _ = fs::remove_dir_all(&first);
        let _ = fs::remove_dir_all(&second);
    }
}
