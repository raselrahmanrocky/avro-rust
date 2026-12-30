//! Discovering, selecting, importing and exporting ANSI encodings (R-D63).
//!
//! The ANSI mapping definitions are external proprietary `.json` files, the
//! way the original app keeps them. They are never compiled into the binary
//! and never listed in source: the menus are built from whatever valid `.json`
//! files are actually found in the local mapping folders, and their file stems
//! are their labels.
//!
//! The folders scanned, in priority order:
//!
//! 1. `AVRO_ANSI_MAPPINGS`, when set (a test/dev override; then it is the only
//!    folder scanned);
//! 2. `%APPDATA%\Avro\assets\ansi_mappings` — where imports are written;
//! 3. folders next to the executable: `assets\ansi_mappings` and `mappings`;
//! 4. the same two folders under the current working directory (running from
//!    a checkout);
//! 5. the legacy folders (`AVRO_ANSI_DIR`, `%PROGRAMDATA%\Avro Keyboard\
//!    AnsiMapping`, `%APPDATA%\Avro\AnsiMapping`).
//!
//! When no valid file is found anywhere, the menu is a single row named
//! [`DEFAULT_ANSI_ENCODING`] (`Default`), and selecting it runs the compiled
//! ANSI V2 (Bijoy Modern) fallback table in `avro-ansi` — an empty install never loses
//! ANSI output and never shows a stale, hardcoded version list.
//!
//! This module is pure data and filesystem work: the windowing toolkit and the
//! shell call these helpers, and the tests run them against a temporary folder.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

/// The single label the picker shows when no mapping file is installed: the
/// compiled fallback table. No encoding name or file name is hardcoded — a
/// discovered file is always named by its own stem.
pub const DEFAULT_ANSI_ENCODING: &str = "Default";

/// Why an ANSI mapping could not be listed, imported, exported or removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnsiMappingError {
    /// A file or folder could not be read or written.
    Io(String),
    /// The loader refused the JSON document.
    Invalid(String),
    /// The source file has no usable name for a menu label.
    MissingName(String),
    /// The label is the reserved `Default` fallback and cannot be replaced.
    ReservedName(String),
    /// No mapping with that label exists.
    NotFound(String),
}

impl std::fmt::Display for AnsiMappingError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(message)
            | Self::Invalid(message)
            | Self::MissingName(message)
            | Self::ReservedName(message)
            | Self::NotFound(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for AnsiMappingError {}

/// The metadata block a mapping file carries, for the Information command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnsiMappingMetadata {
    /// The file's own `Encoding` description.
    pub encoding: String,
    /// The `Type` field (normally `ANSI Encoding`).
    pub kind: String,
    /// The encoding's version.
    pub version: String,
    /// The company that published the table.
    pub company: String,
    /// The original author.
    pub developer: String,
    /// Who last changed the file.
    pub modified_by: String,
    /// Fonts the encoding is meant to be typed with.
    pub suggested_font: String,
}

/// One encoding row in the Tools > Select ANSI Encoding menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnsiMappingRecord {
    /// The label the menus show and the settings file stores: the file stem of
    /// a discovered mapping, or [`DEFAULT_ANSI_ENCODING`] for the compiled
    /// fallback.
    pub label: String,
    /// The JSON file a discovered row came from, or `None` for the compiled
    /// fallback row.
    pub path: Option<PathBuf>,
    /// Whether this row is the compiled `Default` fallback rather than a file.
    pub built_in: bool,
}

/// What an import will store, before the copy is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnsiMappingImportPlan {
    /// The label of the imported encoding (the source file's stem).
    pub label: String,
    /// The file inside the mappings folder the source will be copied to.
    pub destination: PathBuf,
    /// The source's metadata, for the confirmation or Information text.
    pub metadata: AnsiMappingMetadata,
}

/// The folder imported mappings live in:
/// `%APPDATA%\Avro\assets\ansi_mappings`, or `AVRO_ANSI_MAPPINGS` when set.
#[must_use]
pub fn default_ansi_mappings_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("AVRO_ANSI_MAPPINGS").filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("APPDATA")
        .filter(|dir| !dir.is_empty())
        .map(|root| {
            PathBuf::from(root)
                .join("Avro")
                .join("assets")
                .join("ansi_mappings")
        })
}

/// The older folders an already-saved mapping is still discovered from.
///
/// `AVRO_ANSI_DIR` was the harness seam of the original `.AvroEnco` selector,
/// `%PROGRAMDATA%\Avro Keyboard\AnsiMapping` is that selector's folder and
/// `%APPDATA%\Avro\AnsiMapping` is where portable builds kept their copies.
#[must_use]
pub fn legacy_ansi_mappings_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("AVRO_ANSI_DIR").filter(|dir| !dir.is_empty()) {
        dirs.push(PathBuf::from(dir));
    }
    if let Some(root) = std::env::var_os("PROGRAMDATA").filter(|dir| !dir.is_empty()) {
        dirs.push(
            PathBuf::from(root)
                .join("Avro Keyboard")
                .join("AnsiMapping"),
        );
    }
    if let Some(root) = std::env::var_os("APPDATA").filter(|dir| !dir.is_empty()) {
        dirs.push(PathBuf::from(root).join("Avro").join("AnsiMapping"));
    }
    dirs
}

/// The mapping folders shipped beside the executable (or, when running from a
/// checkout, under the current working directory): `assets\ansi_mappings` and
/// `mappings`.
#[must_use]
pub fn executable_ansi_mappings_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        dirs.push(parent.join("assets").join("ansi_mappings"));
        dirs.push(parent.join("mappings"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("assets").join("ansi_mappings"));
        dirs.push(cwd.join("mappings"));
    }
    dirs
}

/// Every folder a mapping file may come from, in priority order with repeats
/// removed. `AVRO_ANSI_MAPPINGS` overrides the whole list.
#[must_use]
pub fn ansi_mapping_search_dirs() -> Vec<PathBuf> {
    if let Some(dir) = std::env::var_os("AVRO_ANSI_MAPPINGS").filter(|dir| !dir.is_empty()) {
        return vec![PathBuf::from(dir)];
    }
    let mut dirs = Vec::new();
    if let Some(dir) = default_ansi_mappings_dir() {
        dirs.push(dir);
    }
    dirs.extend(executable_ansi_mappings_dirs());
    // A development checkout keeps the proprietary mapping files under the
    // project's own `assets` folder; pick them up there when they exist so a
    // local build can resolve a selected version without a manual copy or an
    // environment variable.
    let project_assets = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("assets");
    if project_assets.is_dir() {
        dirs.push(project_assets.join("ansi_mappings"));
    }
    // External overrides (the oracle harness and a user-supplied folder) are
    // still honoured, for folders that may hold the files directly or under an
    // `ansi_mappings` subfolder.
    if let Some(dir) = std::env::var_os("AVRO_ASSETS")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
    {
        dirs.push(dir.join("ansi_mappings"));
        dirs.push(dir);
    }
    dirs.extend(legacy_ansi_mappings_dirs());
    let mut seen = BTreeSet::new();
    dirs.retain(|dir| seen.insert(dir.clone()));
    dirs
}

/// Normalizes a saved encoding label: the reserved `Default` spelling (and an
/// empty value) becomes the canonical row name, anything else is trimmed.
#[must_use]
pub fn canonical_ansi_encoding(encoding: &str) -> String {
    let trimmed = encoding.trim();
    if trimmed.is_empty() || avro_core::ansi::is_default_encoding(trimmed) {
        DEFAULT_ANSI_ENCODING.to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// The metadata block of a mapping document, or empty fields when it has none.
#[must_use]
pub fn metadata_of(document: &str) -> AnsiMappingMetadata {
    let Ok(value) = serde_json::from_str::<Value>(document) else {
        return AnsiMappingMetadata::default();
    };
    let Some(metadata) = value.get("Metadata").and_then(Value::as_object) else {
        return AnsiMappingMetadata::default();
    };
    let text = |key: &str| {
        metadata
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    AnsiMappingMetadata {
        encoding: text("Encoding"),
        kind: text("Type"),
        version: text("Version"),
        company: text("Company"),
        developer: text("Developer"),
        modified_by: text("Modified By"),
        suggested_font: text("Suggested Font"),
    }
}

fn is_json(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
}

fn label_of(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?.trim();
    (!stem.is_empty()).then(|| stem.to_owned())
}

fn validate_document(document: &str, context: &str) -> Result<(), AnsiMappingError> {
    avro_core::ansi::load_encoding_from_json(document)
        .map(|_| ())
        .map_err(|error| AnsiMappingError::Invalid(format!("`{context}`: {error}")))
}

fn read_document(path: &Path) -> Result<String, AnsiMappingError> {
    fs::read_to_string(path)
        .map_err(|error| AnsiMappingError::Io(format!("reading `{}`: {error}", path.display())))
}

fn write_atomic(path: &Path, document: &str) -> Result<(), AnsiMappingError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            AnsiMappingError::Io(format!("creating `{}`: {error}", parent.display()))
        })?;
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let temporary = path.with_extension(format!("json.{stamp}.tmp"));
    fs::write(&temporary, document).map_err(|error| {
        AnsiMappingError::Io(format!("writing `{}`: {error}", temporary.display()))
    })?;
    fs::rename(&temporary, path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        AnsiMappingError::Io(format!("writing `{}`: {error}", path.display()))
    })
}

/// The valid `.json` mapping files in `dirs`, as menu records.
///
/// Each record's label is its file stem. Invalid or unreadable files are
/// skipped; a file named `Default.json` is skipped because `Default` is the
/// reserved fallback row. When the same label exists in two folders the first
/// folder in `dirs` wins. The result is sorted by label and is empty when no
/// file is found — the caller adds the `Default` row.
#[must_use]
pub fn discover_ansi_mappings(dirs: &[PathBuf]) -> Vec<AnsiMappingRecord> {
    let mut records = Vec::new();
    let mut seen = BTreeSet::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_file() && is_json(path))
            .collect();
        paths.sort();
        for path in paths {
            let Some(label) = label_of(&path) else {
                continue;
            };
            if avro_core::ansi::is_default_encoding(&label) {
                continue;
            }
            if !document_valid(&path) {
                continue;
            }
            if !seen.insert(label.to_ascii_lowercase()) {
                continue;
            }
            records.push(AnsiMappingRecord {
                label,
                path: Some(path),
                built_in: false,
            });
        }
    }
    records.sort_by(|left, right| {
        left.label
            .to_ascii_lowercase()
            .cmp(&right.label.to_ascii_lowercase())
    });
    records
}

/// Whether the mapping file at `path` parses and validates.
///
/// The menu asks for the discovered rows on every open, and each file is tens
/// of kilobytes of JSON. Validating one is cached against its modification
/// time and length, so repeated menu opens only stat the files and an edited
/// or replaced file is parsed again.
fn document_valid(path: &Path) -> bool {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    type Validated = (Option<std::time::SystemTime>, u64, bool);
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Validated>>> = OnceLock::new();

    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    let modified = metadata.modified().ok();
    let length = metadata.len();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some((stamp, len, valid)) = map.get(path)
        && *stamp == modified
        && *len == length
    {
        return *valid;
    }
    let valid = fs::read_to_string(path)
        .is_ok_and(|document| validate_document(&document, &path.display().to_string()).is_ok());
    if let Ok(mut map) = cache.lock() {
        map.insert(path.to_path_buf(), (modified, length, valid));
    }
    valid
}

/// The menu rows: every discovered mapping file, or a single compiled
/// `Default` row when no mapping file exists anywhere.
#[must_use]
pub fn ansi_mapping_records(dirs: Option<&[PathBuf]>) -> Vec<AnsiMappingRecord> {
    let fallback_dirs;
    let dirs = match dirs {
        Some(dirs) => dirs,
        None => {
            fallback_dirs = ansi_mapping_search_dirs();
            &fallback_dirs
        }
    };
    let found = discover_ansi_mappings(dirs);
    if found.is_empty() {
        vec![AnsiMappingRecord {
            label: DEFAULT_ANSI_ENCODING.to_owned(),
            path: None,
            built_in: true,
        }]
    } else {
        found
    }
}

/// The menu labels: the stems of the discovered mapping files, or
/// `["Default"]` when none exist. There is no static version list and no
/// `Default` row while any mapping file is present.
#[must_use]
pub fn ansi_mapping_labels(dirs: Option<&[PathBuf]>) -> Vec<String> {
    ansi_mapping_records(dirs)
        .into_iter()
        .map(|record| record.label)
        .collect()
}

/// The discovered mapping file a label selects, or `None` when the label is
/// the `Default` fallback or matches no file. Matching is case-insensitive;
/// a legacy absolute path is accepted too.
#[must_use]
pub fn find_ansi_mapping(dirs: Option<&[PathBuf]>, encoding: &str) -> Option<AnsiMappingRecord> {
    let trimmed = encoding.trim();
    if trimmed.is_empty() || avro_core::ansi::is_default_encoding(trimmed) {
        return None;
    }
    let source = Path::new(trimmed);
    if source.is_absolute() {
        if !source.is_file() {
            return None;
        }
        let document = fs::read_to_string(source).ok()?;
        if validate_document(&document, &source.display().to_string()).is_err() {
            return None;
        }
        return Some(AnsiMappingRecord {
            label: label_of(source).unwrap_or_else(|| trimmed.to_owned()),
            path: Some(source.to_path_buf()),
            built_in: false,
        });
    }
    let fallback_dirs;
    let dirs = match dirs {
        Some(dirs) => dirs,
        None => {
            fallback_dirs = ansi_mapping_search_dirs();
            &fallback_dirs
        }
    };
    discover_ansi_mappings(dirs)
        .into_iter()
        .find(|record| record.label.eq_ignore_ascii_case(trimmed))
}

/// The raw JSON document a saved label selects, when it has a mapping file.
///
/// `None` means there is no file to read: the label is `Default`, or it
/// matches nothing on disk. In that case the caller uses the compiled
/// fallback (`avro_ansi::encoding::fallback_encoding()`); this function never
/// returns a document for the compiled table because it has no JSON form.
#[must_use]
pub fn resolve_ansi_mapping_document(dirs: Option<&[PathBuf]>, encoding: &str) -> Option<String> {
    let record = find_ansi_mapping(dirs, encoding)?;
    let path = record.path?;
    let document = fs::read_to_string(&path).ok()?;
    validate_document(&document, &path.display().to_string())
        .ok()
        .map(|()| document)
}

/// The parsed encoding definition a label selects: the matching mapping file
/// loaded through `load_ansi_encoding_from_path`, or the compiled fallback
/// `Default` table when the label is `Default` or no file matches (including
/// when the mapping folders are empty).
#[must_use]
pub fn resolve_ansi_encoding_definition(
    dirs: Option<&[PathBuf]>,
    encoding: &str,
) -> avro_core::ansi::AnsiEncodingDefinition {
    if let Some(record) = find_ansi_mapping(dirs, encoding)
        && let Some(path) = record.path
        && let Ok(definition) = avro_core::ansi::load_ansi_encoding_from_path(&path)
    {
        return definition;
    }
    avro_core::ansi::fallback_encoding()
}

/// Validates a mapping file and works out where it would be imported.
///
/// The menu label is the source file's stem; the copy is named `<label>.json`
/// in `dir`. The reserved `Default` label is refused so an imported file can
/// never shadow the compiled fallback row.
///
/// # Errors
///
/// [`AnsiMappingError`] when the source cannot be read, is not a valid mapping
/// document, has no usable name, or is named `Default`.
pub fn plan_import_ansi_mapping(
    source: &Path,
    dir: &Path,
) -> Result<AnsiMappingImportPlan, AnsiMappingError> {
    let document = read_document(source)?;
    validate_document(&document, &source.display().to_string())?;
    let label = label_of(source).ok_or_else(|| {
        AnsiMappingError::MissingName(format!(
            "`{}` has no file name to use as an encoding label",
            source.display()
        ))
    })?;
    if avro_core::ansi::is_default_encoding(&label) {
        return Err(AnsiMappingError::ReservedName(format!(
            "`{label}` is reserved for the compiled fallback; rename the file before importing it"
        )));
    }
    let destination = dir.join(format!("{label}.json"));
    Ok(AnsiMappingImportPlan {
        label,
        destination,
        metadata: metadata_of(&document),
    })
}

/// Imports a mapping file into `dir`, returning the stored record.
///
/// The file is validated with the ANSI loader first and copied through a
/// temporary file and a rename, so a failed write cannot leave half a mapping
/// behind. An existing mapping with the same label is replaced.
///
/// # Errors
///
/// [`AnsiMappingError`] when the source is invalid or the destination cannot be
/// written.
pub fn import_ansi_mapping(
    source: &Path,
    dir: &Path,
) -> Result<AnsiMappingRecord, AnsiMappingError> {
    let plan = plan_import_ansi_mapping(source, dir)?;
    let document = read_document(source)?;
    write_atomic(&plan.destination, &document)?;
    Ok(AnsiMappingRecord {
        label: plan.label,
        path: Some(plan.destination),
        built_in: false,
    })
}

/// Writes the mapping a discovered encoding label selects to `destination`.
///
/// The compiled `Default` fallback has no JSON document, so exporting it is
/// refused with [`AnsiMappingError::NotFound`].
///
/// # Errors
///
/// [`AnsiMappingError`] when the label selects no readable mapping file or the
/// destination cannot be written.
pub fn export_ansi_mapping(
    encoding: &str,
    destination: &Path,
    dirs: Option<&[PathBuf]>,
) -> Result<(), AnsiMappingError> {
    let document = resolve_ansi_mapping_document(dirs, encoding).ok_or_else(|| {
        AnsiMappingError::NotFound(format!(
            "`{}` selects no mapping file to export",
            encoding.trim()
        ))
    })?;
    write_atomic(destination, &document)
}

/// Deletes a discovered mapping file from one folder.
///
/// The compiled `Default` fallback cannot be removed, and a label that is not
/// a discovered file in `dir` is reported as not found.
///
/// # Errors
///
/// [`AnsiMappingError`] when the label is reserved, has no file in `dir`, or
/// the file cannot be removed.
pub fn remove_ansi_mapping(label: &str, dir: &Path) -> Result<PathBuf, AnsiMappingError> {
    let trimmed = label.trim();
    if avro_core::ansi::is_default_encoding(trimmed) {
        return Err(AnsiMappingError::ReservedName(format!(
            "`{trimmed}` is the compiled fallback and cannot be deleted"
        )));
    }
    let record = discover_ansi_mappings(&[dir.to_path_buf()])
        .into_iter()
        .find(|record| record.label.eq_ignore_ascii_case(trimmed))
        .ok_or_else(|| {
            AnsiMappingError::NotFound(format!(
                "`{trimmed}` is not a mapping in `{}`",
                dir.display()
            ))
        })?;
    let path = record.path.ok_or_else(|| {
        AnsiMappingError::NotFound(format!("`{trimmed}` has no mapping file to delete"))
    })?;
    fs::remove_file(&path)
        .map_err(|error| AnsiMappingError::Io(format!("removing `{}`: {error}", path.display())))?;
    Ok(path)
}

/// Deletes the mapping file a discovered label selects from the local mapping
/// folders (`AVRO_ANSI_MAPPINGS`, the profile folder, the executable folders
/// and the legacy folders).
///
/// # Errors
///
/// [`AnsiMappingError`] when the label is the compiled `Default` fallback,
/// matches no discovered file, or the file cannot be removed.
pub fn remove_discovered_ansi_mapping(label: &str) -> Result<PathBuf, AnsiMappingError> {
    let trimmed = label.trim();
    if avro_core::ansi::is_default_encoding(trimmed) {
        return Err(AnsiMappingError::ReservedName(format!(
            "`{trimmed}` is the compiled fallback and cannot be deleted"
        )));
    }
    let record = find_ansi_mapping(None, trimmed).ok_or_else(|| {
        AnsiMappingError::NotFound(format!("`{trimmed}` is not a discovered mapping file"))
    })?;
    let path = record.path.ok_or_else(|| {
        AnsiMappingError::NotFound(format!("`{trimmed}` has no mapping file to delete"))
    })?;
    fs::remove_file(&path)
        .map_err(|error| AnsiMappingError::Io(format!("removing `{}`: {error}", path.display())))?;
    Ok(path)
}

/// The location and metadata shown by the Information command, if the label
/// selects a discovered mapping file or the compiled `Default` fallback.
#[must_use]
pub fn describe_ansi_mapping(encoding: &str, dirs: Option<&[PathBuf]>) -> Option<String> {
    let trimmed = encoding.trim();
    if avro_core::ansi::is_default_encoding(trimmed) {
        let fallback = avro_core::ansi::fallback_encoding();
        let mut lines = vec![String::from("Default (compiled fallback)")];
        lines.push(format!("Encoding: {}", fallback.metadata.encoding));
        lines.push(String::from(
            "Compiled ANSI V2 (Bijoy Modern / SutonnyMJ) table built into Avro; no mapping file is needed.",
        ));
        return Some(lines.join("\n"));
    }
    let record = find_ansi_mapping(dirs, trimmed)?;
    let path = record.path.clone()?;
    let document = fs::read_to_string(&path).ok()?;
    let metadata = metadata_of(&document);
    let mut lines = vec![record.label.clone()];
    for (name, value) in [
        ("Encoding", metadata.encoding.as_str()),
        ("Type", metadata.kind.as_str()),
        ("Version", metadata.version.as_str()),
        ("Company", metadata.company.as_str()),
        ("Developer", metadata.developer.as_str()),
        ("Modified By", metadata.modified_by.as_str()),
        ("Suggested Font", metadata.suggested_font.as_str()),
    ] {
        if !value.is_empty() {
            lines.push(format!("{name}: {value}"));
        }
    }
    lines.push(format!("Mapping file: {}", path.display()));
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal valid ANSI mapping document (as an external `.json` file).
    const MINIMAL_MAPPING: &str = r##"{
        "Metadata": { "Encoding": "ANSI test", "Type": "ANSI Encoding", "Version": "1.0" },
        "Constants": {
            "Consonants": {
                "A_Reph": { "UnicodeKey": "", "Value": "" },
                "A_K": { "UnicodeKey": "#$0995", "Value": "#$0058" },
                "A_Quote": { "UnicodeKey": "#$201C", "Value": "#$0171" }
            },
            "VowelsAndKars": {
                "A_AA": { "UnicodeKey": "#$0986", "Value": "#$0041#$0076" },
                "A_UKar1": { "UnicodeKey": "#$09C1", "Value": "#$0079" }
            }
        },
        "PreReplacements": [
            { "Key": "#$201C", "Value": "#{A_Quote}", "Comment": "quotes first" }
        ],
        "FullFormReplacements": [
            { "Key": "#$09A8#$09CD#$09A4", "Value": "#$5A#$A5", "Comment": "nta" }
        ],
        "PostReplacements": [
            { "Key": "#$0058#$0079", "Value": "#$0078", "Comment": "final" }
        ]
    }"##;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "avro-ansi-mappings-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn the_default_row_is_shown_only_when_no_mapping_file_exists() {
        // No files at all: one compiled "Default" row, never a stale list.
        let dir = temp_dir("empty");
        assert!(discover_ansi_mappings(std::slice::from_ref(&dir)).is_empty());
        let records = ansi_mapping_records(Some(std::slice::from_ref(&dir)));
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].label, DEFAULT_ANSI_ENCODING);
        assert_eq!(DEFAULT_ANSI_ENCODING, "Default");
        assert_eq!(records[0].path, None);
        assert!(records[0].built_in);
        assert_eq!(
            ansi_mapping_labels(Some(std::slice::from_ref(&dir))),
            ["Default"]
        );

        // The label is reserved: it cannot be imported or removed.
        let source = temp_dir("default-source").join("Default.json");
        fs::write(&source, MINIMAL_MAPPING).expect("write");
        assert!(matches!(
            plan_import_ansi_mapping(&source, &dir),
            Err(AnsiMappingError::ReservedName(_))
        ));
        assert!(matches!(
            remove_ansi_mapping("Default", &dir),
            Err(AnsiMappingError::ReservedName(_))
        ));
        assert!(matches!(
            remove_discovered_ansi_mapping("Default"),
            Err(AnsiMappingError::ReservedName(_))
        ));

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(source.parent().expect("parent"));
    }

    #[test]
    fn only_valid_json_files_are_listed_and_no_default_row_appears() {
        // Three `.json` files but only two valid mappings: the menu shows those
        // two and no "Default" row.
        let dir = temp_dir("files");
        fs::write(dir.join("zeta.json"), MINIMAL_MAPPING).expect("write");
        fs::write(dir.join("Alpha.json"), MINIMAL_MAPPING).expect("write");
        fs::write(dir.join("Broken.json"), r#"{"Metadata": {}}"#).expect("write");
        fs::write(dir.join("notes.txt"), "ignored").expect("write");
        fs::write(dir.join("Default.json"), MINIMAL_MAPPING).expect("write");

        let records = ansi_mapping_records(Some(std::slice::from_ref(&dir)));
        let labels: Vec<&str> = records.iter().map(|record| record.label.as_str()).collect();
        assert_eq!(labels, ["Alpha", "zeta"]);
        assert!(
            records
                .iter()
                .all(|record| !record.built_in && record.path.is_some())
        );
        assert!(!labels.contains(&"Default"));
        assert_eq!(
            ansi_mapping_labels(Some(std::slice::from_ref(&dir))),
            ["Alpha", "zeta"]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn discovery_across_folders_keeps_the_first_label_and_sorts_the_menu() {
        let first = temp_dir("first");
        let second = temp_dir("second");
        // The first folder's Alpha has ক -> X; the second's has the default K,
        // so the first one winning is observable.
        fs::write(first.join("Alpha.json"), MINIMAL_MAPPING).expect("write");
        fs::write(second.join("Alpha.json"), "not the same file").expect("write");
        fs::write(second.join("zeta.json"), MINIMAL_MAPPING).expect("write");

        let records = discover_ansi_mappings(&[first.clone(), second.clone()]);
        let labels: Vec<&str> = records.iter().map(|record| record.label.as_str()).collect();
        assert_eq!(labels, ["Alpha", "zeta"]);
        assert_eq!(
            records[0].path.as_deref(),
            Some(first.join("Alpha.json").as_path()),
            "the first folder's file wins"
        );
        let _ = fs::remove_dir_all(&first);
        let _ = fs::remove_dir_all(&second);
    }

    #[test]
    fn empty_directory_and_default_selection_use_the_compiled_fallback() {
        let empty = temp_dir("fallback-empty");
        // Nothing to read as a document.
        assert_eq!(
            resolve_ansi_mapping_document(Some(std::slice::from_ref(&empty)), "Default"),
            None
        );
        assert_eq!(
            resolve_ansi_mapping_document(Some(std::slice::from_ref(&empty)), "Any File Name"),
            None
        );
        // Either the "Default" selection or a missing label with no files at
        // all gives the compiled Bijoy Modern table.
        for label in ["Default", "default", "V2 (Bijoy Modern)", "Missing"] {
            let definition =
                resolve_ansi_encoding_definition(Some(std::slice::from_ref(&empty)), label);
            assert_eq!(definition.convert("আ"), "Av", "{label}");
            assert_eq!(definition.convert("চিরদিন"), "wPiw\u{0060}b", "{label}");
            assert_eq!(
                definition.convert("\u{09A6}\u{09CD}\u{09A6}"),
                "\u{00CF}",
                "{label}"
            );
            assert_eq!(
                definition.metadata.encoding, "ANSI V2 (Bijoy Modern)",
                "the compiled fallback is the V2 table"
            );
            // A V2-only full form (ম্ন -> ¤œ) proves the fallback carries the
            // V2 values rather than the old V1/compiled-registry glyphs.
            assert_eq!(
                definition.convert("\u{09AE}\u{09CD}\u{09A8}"),
                "\u{00A4}\u{0153}",
                "{label}"
            );
        }
        // The fallback info text is available without any file.
        let info =
            describe_ansi_mapping("Default", Some(std::slice::from_ref(&empty))).expect("info");
        assert!(info.contains("compiled fallback"), "{info}");
        assert!(describe_ansi_mapping("Missing", Some(std::slice::from_ref(&empty))).is_none());
        // The compiled fallback has no file to export or delete.
        assert!(matches!(
            export_ansi_mapping(
                "Default",
                &empty.join("out.json"),
                Some(std::slice::from_ref(&empty))
            ),
            Err(AnsiMappingError::NotFound(_))
        ));
        let _ = fs::remove_dir_all(&empty);
    }

    #[test]
    fn a_discovered_file_resolves_through_the_runtime_loader() {
        let dir = temp_dir("resolve");
        fs::write(dir.join("My Table.json"), MINIMAL_MAPPING).expect("write");
        let dirs = vec![dir.clone()];

        // The document is the file's JSON and the parsed definition is the
        // file's table, not the compiled one.
        let document = resolve_ansi_mapping_document(Some(&dirs), "My Table").expect("document");
        assert!(document.contains("\"ANSI test\""));
        assert_eq!(
            resolve_ansi_mapping_document(Some(&dirs), "my table").as_deref(),
            Some(document.as_str()),
            "label matching is case-insensitive"
        );
        let definition = resolve_ansi_encoding_definition(Some(&dirs), "My Table");
        assert_eq!(definition.convert("ক"), "X", "the file's own ক glyph");
        assert_eq!(definition.convert("আ"), "Av");
        assert_eq!(definition.metadata.encoding, "ANSI test");

        // A label that names no file falls back to the compiled table.
        let fallback = resolve_ansi_encoding_definition(Some(&dirs), "No Such Encoding");
        assert_eq!(fallback.convert("ক"), "K");
        assert_eq!(
            resolve_ansi_mapping_document(Some(&dirs), "No Such Encoding"),
            None
        );
        // The menu never adds Default while files exist.
        assert_eq!(ansi_mapping_labels(Some(&dirs)), ["My Table"]);

        let info = describe_ansi_mapping("My Table", Some(&dirs)).expect("info");
        assert!(info.contains("My Table"), "{info}");
        assert!(info.contains("ANSI test"), "{info}");
        assert!(info.contains("Mapping file:"), "{info}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_imported_mapping_is_listed_resolved_exported_and_removed() {
        let dir = temp_dir("import");
        let source_dir = temp_dir("source");
        let source = source_dir.join("My Custom Encoding.json");
        fs::write(&source, MINIMAL_MAPPING).expect("source");

        let plan = plan_import_ansi_mapping(&source, &dir).expect("plan");
        assert_eq!(plan.label, "My Custom Encoding");
        assert_eq!(plan.destination, dir.join("My Custom Encoding.json"));
        assert_eq!(plan.metadata.encoding, "ANSI test");

        let record = import_ansi_mapping(&source, &dir).expect("import");
        assert_eq!(record.label, "My Custom Encoding");
        assert!(!record.built_in);
        assert_eq!(record.path.as_deref(), Some(plan.destination.as_path()));
        assert!(plan.destination.is_file());

        let labels = ansi_mapping_labels(Some(std::slice::from_ref(&dir)));
        assert_eq!(labels, ["My Custom Encoding"]);

        let resolved =
            resolve_ansi_mapping_document(Some(std::slice::from_ref(&dir)), "My Custom Encoding")
                .expect("custom resolves");
        assert_eq!(resolved, MINIMAL_MAPPING);
        assert!(
            resolve_ansi_mapping_document(Some(std::slice::from_ref(&dir)), "No Such Encoding")
                .is_none()
        );

        let destination = source_dir.join("exported.json");
        export_ansi_mapping(
            "My Custom Encoding",
            &destination,
            Some(std::slice::from_ref(&dir)),
        )
        .expect("export");
        assert_eq!(
            fs::read_to_string(&destination).expect("text"),
            MINIMAL_MAPPING
        );

        let description =
            describe_ansi_mapping("My Custom Encoding", Some(std::slice::from_ref(&dir)))
                .expect("info");
        assert!(description.contains("My Custom Encoding"));
        assert!(description.contains("Mapping file:"));

        let removed = remove_ansi_mapping("My Custom Encoding", &dir).expect("remove");
        assert_eq!(removed, plan.destination);
        assert!(!plan.destination.exists());
        assert!(remove_ansi_mapping("My Custom Encoding", &dir).is_err());
        // After the only file is gone, the menu is back to the Default row.
        assert_eq!(
            ansi_mapping_labels(Some(std::slice::from_ref(&dir))),
            ["Default"]
        );

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&source_dir);
    }

    #[test]
    fn a_file_that_is_not_a_mapping_is_refused_and_never_listed() {
        let dir = temp_dir("invalid");
        let source = dir.join("Broken.json");
        fs::write(
            &source,
            r#"{"Metadata": {"Encoding": "not really a table"}}"#,
        )
        .expect("write");
        let error = plan_import_ansi_mapping(&source, &dir).expect_err("invalid");
        assert!(matches!(error, AnsiMappingError::Invalid(_)), "{error}");
        assert!(discover_ansi_mappings(std::slice::from_ref(&dir)).is_empty());
        assert!(import_ansi_mapping(&dir.join("missing.json"), &dir).is_err());
        fs::write(&source, "not json at all").expect("write");
        assert!(matches!(
            plan_import_ansi_mapping(&source, &dir),
            Err(AnsiMappingError::Invalid(_))
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_listed_mapping_uses_its_file_stem_as_label() {
        let dir = temp_dir("list");
        fs::write(dir.join("zeta.json"), MINIMAL_MAPPING).expect("write");
        fs::write(dir.join("Alpha.json"), MINIMAL_MAPPING).expect("write");
        fs::write(dir.join("notes.txt"), "ignored").expect("write");
        let records = discover_ansi_mappings(std::slice::from_ref(&dir));
        let labels: Vec<&str> = records.iter().map(|record| record.label.as_str()).collect();
        assert_eq!(labels, ["Alpha", "zeta"]);
        assert!(
            records
                .iter()
                .all(|record| !record.built_in && record.path.is_some())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn imported_mappings_live_under_appdata_avro_assets_ansi_mappings() {
        if std::env::var_os("AVRO_ANSI_MAPPINGS").is_some()
            || std::env::var_os("APPDATA").is_none_or(|dir| dir.is_empty())
        {
            return;
        }
        let dir = default_ansi_mappings_dir().expect("APPDATA is set");
        assert!(dir.ends_with(Path::new("Avro").join("assets").join("ansi_mappings")));
    }
}
