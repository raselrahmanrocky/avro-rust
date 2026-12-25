//! The layouts folder: seeding, discovery, import and export.
//!
//! Every layout the shell can switch to lives as one file in
//! `%APPDATA%\Avro\layouts` (overridable with `AVRO_LAYOUTS`). Shipped layouts
//! are seeded there as `.avrolayout` packages on first run; a user's custom
//! layouts are imported into the same folder as `.avrolayout` or `.json`.

use std::fs;
use std::path::{Path, PathBuf};

use avro_core::layout::{
    AVROLAYOUT_VERSION, Layout, LayoutError, StudioEngine, load_json, package_document,
    unwrap_document,
};

/// The layouts shipped with the shell, in menu order.
///
/// The built-in phonetic engine (`avrophonetic*`) is not a document and is not
/// part of this list.
pub const SHIPPED_LAYOUTS: [&str; 10] = [
    "avro-phonetic-official",
    "avro-phonetic-kontho",
    "avro-easy-modern",
    "bijoy-layout",
    "borno-fixed-modern",
    "kyo-arabic",
    "munir-optima-modern",
    "jatiya-modern",
    "probhat-modern",
    "unibijoy-modern",
];

/// The on-disk format of a layout file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayoutFormat {
    /// A packaged `.avrolayout` document.
    AvroLayout,
    /// A raw `.json` layout document.
    Json,
}

impl LayoutFormat {
    /// The file extension, without the dot.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::AvroLayout => "avrolayout",
            Self::Json => "json",
        }
    }

    /// The format named by a path's extension.
    #[must_use]
    pub fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        if extension.eq_ignore_ascii_case("avrolayout") {
            Some(Self::AvroLayout)
        } else if extension.eq_ignore_ascii_case("json") {
            Some(Self::Json)
        } else {
            None
        }
    }
}

/// One layout file found in the layouts folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutRecord {
    /// The file stem used as the saved layout id.
    pub slug: String,
    /// The layout's schema id.
    pub id: String,
    /// The display name shown in the menu.
    pub name: String,
    /// Whether the layout types through a phonetic engine.
    pub phonetic: bool,
    /// The file format.
    pub format: LayoutFormat,
    /// The path of the layout file.
    pub path: PathBuf,
}

/// The identity of a layout document, without its file location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutInfo {
    /// The layout's schema id.
    pub id: String,
    /// The display name.
    pub name: String,
    /// Whether the layout types through a phonetic engine.
    pub phonetic: bool,
}

/// The result of planning an import: what will be imported and where it lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPlan {
    /// The layout read from the source file.
    pub layout: LayoutInfo,
    /// The source file's format, which the folder copy keeps.
    pub format: LayoutFormat,
    /// The path the layout will be written to inside the folder.
    pub destination: PathBuf,
}

/// The folder holding every layout file.
///
/// `AVRO_LAYOUTS` overrides the default `%APPDATA%\Avro\layouts`, which keeps
/// tests and portable runs away from the user's real folder.
#[must_use]
pub fn default_layouts_dir() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("AVRO_LAYOUTS")
        && !path.is_empty()
    {
        return Some(PathBuf::from(path));
    }
    std::env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("Avro").join("layouts"))
}

fn io_error(context: &str, error: &std::io::Error) -> LayoutError {
    LayoutError::InvalidSchema(format!("{context}: {error}"))
}

fn info_of(layout: &Layout) -> LayoutInfo {
    let id = layout.id.as_str().trim().to_owned();
    let name = layout.name.trim().to_owned();
    let name = if name.is_empty() {
        if id.is_empty() {
            "Untitled Layout".to_owned()
        } else {
            id.clone()
        }
    } else {
        name
    };
    let phonetic = layout.studio_engine() == Some(StudioEngine::Phonetic)
        || id.to_ascii_lowercase().contains("phonetic")
        || name.to_ascii_lowercase().contains("phonetic");
    LayoutInfo {
        id: if id.is_empty() { name.clone() } else { id },
        name,
        phonetic,
    }
}

/// The slug a layout file is named with.
#[must_use]
pub fn slugify(value: &str) -> String {
    let mut slug = String::new();
    let mut pending_dash = false;
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !slug.is_empty() {
                slug.push('-');
            }
            pending_dash = false;
            slug.push(ch.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    if slug.is_empty() {
        "layout".to_owned()
    } else {
        slug
    }
}

fn shipped_rank(slug: &str, layout_id: &str, layout_name: &str) -> usize {
    let slug = slug.to_ascii_lowercase();
    let id = layout_id.to_ascii_lowercase();
    let name = layout_name.to_ascii_lowercase();
    let aliases =
        |value: &str| value == "kyo arabic easy (arabic phonetic)" || value == "kyo-arabic";
    SHIPPED_LAYOUTS
        .iter()
        .position(|shipped| {
            *shipped == slug
                || *shipped == id
                || *shipped == name
                || (*shipped == "kyo-arabic" && (aliases(&id) || aliases(&name)))
        })
        .unwrap_or(SHIPPED_LAYOUTS.len())
}

fn inspect_path(path: &Path) -> Result<(LayoutInfo, LayoutFormat), LayoutError> {
    let format = LayoutFormat::from_path(path).ok_or_else(|| {
        LayoutError::InvalidSchema(format!(
            "`{}` is not a .avrolayout or .json file",
            path.display()
        ))
    })?;
    let bytes = fs::read(path)
        .map_err(|error| io_error(&format!("reading `{}`", path.display()), &error))?;
    let layout = load_json(&bytes)?;
    Ok((info_of(&layout), format))
}

fn record_for_path(path: &Path) -> Option<LayoutRecord> {
    let (layout, format) = inspect_path(path).ok()?;
    let slug = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::to_owned)?;
    Some(LayoutRecord {
        slug,
        id: layout.id,
        name: layout.name,
        phonetic: layout.phonetic,
        format,
        path: path.to_path_buf(),
    })
}

fn write_document(path: &Path, contents: &str) -> Result<(), LayoutError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| io_error(&format!("creating `{}`", parent.display()), &error))?;
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, contents)
        .map_err(|error| io_error(&format!("writing `{}`", temporary.display()), &error))?;
    fs::rename(&temporary, path)
        .map_err(|error| io_error(&format!("writing `{}`", path.display()), &error))
}

fn packaged_for(slug: &str) -> Result<String, LayoutError> {
    let document = crate::shipped_layout_document(slug)
        .ok_or_else(|| LayoutError::UnknownLayout(slug.to_owned()))?;
    package_document(document.as_bytes())
}

/// Writes the shipped layouts into `dir` without replacing existing files.
///
/// Returns how many files were created. The folder is created when missing.
///
/// # Errors
///
/// [`LayoutError`] when the folder or a file cannot be written.
pub fn ensure_default_layouts(dir: &Path) -> Result<usize, LayoutError> {
    fs::create_dir_all(dir)
        .map_err(|error| io_error(&format!("creating `{}`", dir.display()), &error))?;
    let mut written = 0;
    for slug in SHIPPED_LAYOUTS {
        let path = dir.join(format!("{slug}.{}", LayoutFormat::AvroLayout.extension()));
        if path.exists() {
            continue;
        }
        write_document(&path, &packaged_for(slug)?)?;
        written += 1;
    }
    Ok(written)
}

/// Lists every valid layout file in `dir`.
///
/// Shipped layouts come first in menu order, then custom layouts sorted by
/// file name. Files that do not parse are skipped.
#[must_use]
pub fn list_layouts(dir: &Path) -> Vec<LayoutRecord> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut records: Vec<LayoutRecord> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && LayoutFormat::from_path(path).is_some())
        .filter_map(|path| record_for_path(&path))
        .collect();
    records.sort_by(|left, right| {
        shipped_rank(&left.slug, &left.id, &left.name)
            .cmp(&shipped_rank(&right.slug, &right.id, &right.name))
            .then_with(|| {
                left.slug
                    .to_ascii_lowercase()
                    .cmp(&right.slug.to_ascii_lowercase())
            })
    });
    records
}

/// Finds one layout record by its file slug.
#[must_use]
pub fn record_by_slug(dir: &Path, slug: &str) -> Option<LayoutRecord> {
    list_layouts(dir).into_iter().find(|record| {
        record.slug.eq_ignore_ascii_case(slug) || record.id.eq_ignore_ascii_case(slug)
    })
}

fn active_record(dir: &Path, id: &str, name: &str) -> Option<LayoutRecord> {
    let id = id.trim();
    let name = name.trim();
    let records = list_layouts(dir);
    records
        .iter()
        .find(|record| record.slug.eq_ignore_ascii_case(id) || record.id == id)
        .or_else(|| {
            records
                .iter()
                .find(|record| record.id.eq_ignore_ascii_case(id))
        })
        .or_else(|| {
            (!name.is_empty())
                .then(|| {
                    records
                        .iter()
                        .find(|record| record.name.eq_ignore_ascii_case(name))
                })
                .flatten()
        })
        .or_else(|| {
            records
                .iter()
                .find(|record| record.name.eq_ignore_ascii_case(id))
        })
        .cloned()
}

/// Reads the layout document selected by a saved id or display name.
#[must_use]
pub fn active_document(dir: &Path, id: &str, name: &str) -> Option<String> {
    let record = active_record(dir, id, name)?;
    fs::read_to_string(record.path).ok()
}

/// Reads the layout document of a file slug.
#[must_use]
pub fn document_by_slug(dir: &Path, slug: &str) -> Option<String> {
    let record = record_by_slug(dir, slug)?;
    fs::read_to_string(record.path).ok()
}

/// Writes a layout file to a new location in the chosen format.
///
/// The destination extension decides the format: `.json` writes the raw layout
/// document, `.avrolayout` writes a package. Both round-trip through
/// [`avro_core::layout::load_json`].
///
/// # Errors
///
/// [`LayoutError`] when the source is not a valid layout, the destination has
/// another extension or the file cannot be written.
pub fn export_layout(source: &Path, destination: &Path) -> Result<LayoutInfo, LayoutError> {
    let format = LayoutFormat::from_path(destination).ok_or_else(|| {
        LayoutError::InvalidSchema(format!(
            "`{}` must end in .avrolayout or .json",
            destination.display()
        ))
    })?;
    let bytes = fs::read(source)
        .map_err(|error| io_error(&format!("reading `{}`", source.display()), &error))?;
    let layout = load_json(&bytes)?;
    let info = info_of(&layout);
    let contents = match format {
        LayoutFormat::AvroLayout => package_document(&bytes)?,
        LayoutFormat::Json => {
            let raw = unwrap_document(&bytes)?;
            let value: serde_json::Value = serde_json::from_slice(&raw)
                .map_err(|error| LayoutError::InvalidSchema(format!("JSON: {error}")))?;
            let mut text = serde_json::to_string_pretty(&value)
                .map_err(|error| LayoutError::InvalidSchema(format!("JSON: {error}")))?;
            text.push('\n');
            text
        }
    };
    write_document(destination, &contents)?;
    Ok(info)
}

/// Validates a layout file and works out where it would be imported.
///
/// The destination file keeps the source format and is named after the
/// layout's id, so importing the same layout twice replaces the same file.
///
/// # Errors
///
/// [`LayoutError`] when the source is not a readable `.avrolayout` or `.json`
/// layout document.
pub fn plan_import(source: &Path, dir: &Path) -> Result<ImportPlan, LayoutError> {
    let (layout, format) = inspect_path(source)?;
    let slug = slugify(&layout.id);
    // A layout id lives in at most one file: importing a JSON copy of a layout
    // that already exists as `.avrolayout` replaces that file in its format, so
    // the menu and the saved id never see two files for the same slug.
    if let Some(existing) = list_layouts(dir)
        .into_iter()
        .find(|record| record.slug.eq_ignore_ascii_case(&slug))
    {
        let existing_format = existing.format;
        return Ok(ImportPlan {
            layout,
            format: existing_format,
            destination: existing.path,
        });
    }
    let destination = dir.join(format!("{slug}.{}", format.extension()));
    Ok(ImportPlan {
        layout,
        format,
        destination,
    })
}

/// Imports a layout file into `dir`, returning the stored record.
///
/// The source format (`.avrolayout` or `.json`) is kept. An existing file with
/// the same destination name is replaced.
///
/// # Errors
///
/// [`LayoutError`] when the source is invalid or the destination cannot be
/// written.
pub fn import_layout(source: &Path, dir: &Path) -> Result<LayoutRecord, LayoutError> {
    let plan = plan_import(source, dir)?;
    export_layout(source, &plan.destination)?;
    record_for_path(&plan.destination).ok_or_else(|| {
        LayoutError::InvalidSchema(format!(
            "imported layout `{}` could not be read back",
            plan.destination.display()
        ))
    })
}

/// Deletes a layout file from `dir` by slug.
///
/// # Errors
///
/// [`LayoutError`] when no layout with that slug exists or the file cannot be
/// removed.
pub fn remove_layout(dir: &Path, slug: &str) -> Result<(), LayoutError> {
    let record =
        record_by_slug(dir, slug).ok_or_else(|| LayoutError::UnknownLayout(slug.to_owned()))?;
    fs::remove_file(&record.path)
        .map_err(|error| io_error(&format!("removing `{}`", record.path.display()), &error))
}

/// The `.avrolayout` package version written by [`export_layout`].
#[must_use]
pub const fn avrolayout_version() -> u32 {
    AVROLAYOUT_VERSION
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("avro-layouts-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn slugify_makes_safe_file_stems() {
        assert_eq!(slugify("Avro Easy"), "avro-easy");
        assert_eq!(slugify("  My_Layout!! 2 "), "my-layout-2");
        assert_eq!(slugify("বাংলা"), "layout");
    }

    #[test]
    fn seeding_writes_shipped_packages_once() {
        let dir = temp_dir("seed");
        assert_eq!(ensure_default_layouts(&dir).expect("seed"), 10);
        let first = list_layouts(&dir);
        assert_eq!(first.len(), 10);
        assert!(
            first
                .iter()
                .all(|record| record.format == LayoutFormat::AvroLayout)
        );
        assert_eq!(first[0].slug, "avro-phonetic-official");
        assert_eq!(ensure_default_layouts(&dir).expect("seed again"), 0);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn import_export_preserve_the_chosen_format() {
        let dir = temp_dir("import");
        ensure_default_layouts(&dir).expect("seed");
        let packaged = dir.join("bijoy-layout.avrolayout");
        let exported_json = dir.join("bijoy.json");
        let info = export_layout(&packaged, &exported_json).expect("export json");
        assert_eq!(info.id, "bijoy-layout");

        let imported = dir.join("imported");
        let record = import_layout(&exported_json, &imported).expect("import");
        assert_eq!(record.slug, "bijoy-layout");
        assert_eq!(record.format, LayoutFormat::Json);
        assert!(imported.join("bijoy-layout.json").is_file());

        let exported_back = dir.join("bijoy-copy.avrolayout");
        export_layout(&record.path, &exported_back).expect("export package");
        let document = fs::read_to_string(&exported_back).expect("package text");
        assert!(document.contains("\"format\": \"avrolayout\""));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn importing_the_same_id_keeps_one_file_per_slug() {
        let dir = temp_dir("replace");
        ensure_default_layouts(&dir).expect("seed");
        let packaged = dir.join("bijoy-layout.avrolayout");
        let json_copy = dir.join("copy.json");
        export_layout(&packaged, &json_copy).expect("export json");
        let plan = plan_import(&json_copy, &dir).expect("plan");
        assert_eq!(
            plan.destination, packaged,
            "same id replaces the existing file"
        );
        assert_eq!(plan.format, LayoutFormat::AvroLayout);
        import_layout(&json_copy, &dir).expect("import");
        let records: Vec<_> = list_layouts(&dir)
            .into_iter()
            .filter(|record| record.slug == "bijoy-layout")
            .collect();
        assert_eq!(records.len(), 1);
        assert!(!dir.join("bijoy-layout.json").exists());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn active_document_resolves_slug_and_name() {
        let dir = temp_dir("active");
        ensure_default_layouts(&dir).expect("seed");
        let by_slug = active_document(&dir, "probhat-modern", "").expect("by slug");
        let by_name = active_document(&dir, "", "Probhat").expect("by name");
        assert_eq!(by_slug, by_name);
        assert!(active_document(&dir, "no-such-layout", "").is_none());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn removing_a_layout_deletes_its_file() {
        let dir = temp_dir("remove");
        ensure_default_layouts(&dir).expect("seed");
        remove_layout(&dir, "probhat-modern").expect("remove");
        assert!(record_by_slug(&dir, "probhat-modern").is_none());
        assert!(remove_layout(&dir, "probhat-modern").is_err());
        fs::remove_dir_all(&dir).ok();
    }
}
