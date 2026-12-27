//! Selecting, importing and exporting ANSI encodings.
//!
//! The seven shipped encodings (`V1` … `V7`) are JSON documents bundled with
//! `avro-ansi`; the user can add more by importing a `.json` mapping file. An
//! imported file is copied to `%APPDATA%\Avro\assets\ansi_mappings` and is
//! selected by its file stem, the label the menus show. The older
//! `%PROGRAMDATA%\Avro Keyboard\AnsiMapping` folder and an explicit
//! `ansi_mapping` path in a saved configuration are still read when a label is
//! not found in the current folder.
//!
//! This module is pure data and filesystem work: the windowing toolkit and the
//! shell call these helpers, and the tests run them against a temporary folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

/// The seven shipped ANSI encoding labels, in menu order.
pub const BUILTIN_ANSI_ENCODINGS: [&str; 7] = [
    "V1 (Avro & Bijoy 2003)",
    "V2 (Bijoy Modern)",
    "V3 (STM & Soumili)",
    "V4 (Perfect Typist)",
    "V5 (SRV & Samit & TopType)",
    "V6 (BanglaPedia-Lekhoni)",
    "V7 (AdarshaLipi-Proshika)",
];

/// The label of the encoding selected on a fresh profile: V2, Bijoy Modern.
pub const DEFAULT_ANSI_ENCODING: &str = "V2 (Bijoy Modern)";

/// The zero-based position of [`DEFAULT_ANSI_ENCODING`] in
/// [`BUILTIN_ANSI_ENCODINGS`].
pub const DEFAULT_ANSI_ENCODING_INDEX: usize = 1;

/// Why an ANSI mapping could not be listed, imported, exported or removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnsiMappingError {
    /// A file or folder could not be read or written.
    Io(String),
    /// The loader refused the JSON document.
    Invalid(String),
    /// The source file has no usable name for a menu label.
    MissingName(String),
    /// The label is one of the shipped encodings and cannot be replaced.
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
    /// The label the menus show and the settings file stores.
    pub label: String,
    /// The JSON file, or `None` for a shipped encoding.
    pub path: Option<PathBuf>,
    /// Whether this row is one of the seven shipped encodings.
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

/// The older folders an already-saved encoding label is still looked up in.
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

/// The shipped label at `index`, or [`DEFAULT_ANSI_ENCODING`] when out of range.
#[must_use]
pub fn builtin_ansi_encoding_label(index: usize) -> &'static str {
    BUILTIN_ANSI_ENCODINGS
        .get(index)
        .copied()
        .unwrap_or(DEFAULT_ANSI_ENCODING)
}

/// The position of a shipped encoding in [`BUILTIN_ANSI_ENCODINGS`].
///
/// Accepts the menu label, its `vN` id, and any alias the loader resolves to
/// the same document (for example the file's own `Metadata.Encoding` name).
/// Returns `None` for a custom label.
#[must_use]
pub fn builtin_ansi_encoding_index(encoding: &str) -> Option<usize> {
    let trimmed = encoding.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(index) = BUILTIN_ANSI_ENCODINGS
        .iter()
        .position(|label| label.eq_ignore_ascii_case(trimmed))
    {
        return Some(index);
    }
    let token = trimmed
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if let Some(digits) = token.strip_prefix('v')
        && let Ok(version) = digits.parse::<usize>()
        && (1..=BUILTIN_ANSI_ENCODINGS.len()).contains(&version)
    {
        return Some(version - 1);
    }
    let document = avro_core::ansi::builtin_encoding_json(trimmed)?;
    BUILTIN_ANSI_ENCODINGS.iter().position(|label| {
        avro_core::ansi::builtin_encoding_json(label).is_some_and(|candidate| candidate == document)
    })
}

/// Normalizes a saved encoding label: a built-in alias becomes its menu label,
/// any other label is trimmed and otherwise kept as written.
#[must_use]
pub fn canonical_ansi_encoding(encoding: &str) -> String {
    if let Some(index) = builtin_ansi_encoding_index(encoding) {
        return BUILTIN_ANSI_ENCODINGS[index].to_owned();
    }
    encoding.trim().to_owned()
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

/// Lists the valid custom `.json` mappings in `dir`, sorted by label.
///
/// Shipped labels and files that do not parse are skipped.
#[must_use]
pub fn list_custom_ansi_mappings(dir: &Path) -> Vec<AnsiMappingRecord> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for path in entries.filter_map(Result::ok).map(|entry| entry.path()) {
        if !path.is_file() || !is_json(&path) {
            continue;
        }
        let Some(label) = label_of(&path) else {
            continue;
        };
        if builtin_ansi_encoding_index(&label).is_some() {
            continue;
        }
        let Ok(document) = fs::read_to_string(&path) else {
            continue;
        };
        if validate_document(&document, &path.display().to_string()).is_err() {
            continue;
        }
        records.push(AnsiMappingRecord {
            label,
            path: Some(path),
            built_in: false,
        });
    }
    records.sort_by(|left, right| {
        left.label
            .to_ascii_lowercase()
            .cmp(&right.label.to_ascii_lowercase())
    });
    records
}

/// Every selectable encoding, shipped rows first and then the custom files in
/// `dir`.
#[must_use]
pub fn ansi_mapping_records(dir: Option<&Path>) -> Vec<AnsiMappingRecord> {
    let mut records: Vec<AnsiMappingRecord> = BUILTIN_ANSI_ENCODINGS
        .iter()
        .map(|label| AnsiMappingRecord {
            label: (*label).to_owned(),
            path: None,
            built_in: true,
        })
        .collect();
    if let Some(dir) = dir {
        records.extend(list_custom_ansi_mappings(dir));
    }
    records
}

/// The menu labels of every selectable encoding: shipped rows first, then the
/// custom files in `dir`.
#[must_use]
pub fn ansi_mapping_labels(dir: Option<&Path>) -> Vec<String> {
    ansi_mapping_records(dir)
        .into_iter()
        .map(|record| record.label)
        .collect()
}

fn custom_document_in_dir(dir: &Path, label: &str) -> Option<String> {
    if !dir.is_dir() {
        return None;
    }
    for candidate in [dir.join(label), dir.join(format!("{label}.json"))] {
        if candidate.is_file()
            && let Ok(document) = fs::read_to_string(&candidate)
            && validate_document(&document, &candidate.display().to_string()).is_ok()
        {
            return Some(document);
        }
    }
    let entries = fs::read_dir(dir).ok()?;
    for path in entries.filter_map(Result::ok).map(|entry| entry.path()) {
        if !path.is_file() || !is_json(&path) {
            continue;
        }
        let Some(stem) = label_of(&path) else {
            continue;
        };
        if !stem.eq_ignore_ascii_case(label) {
            continue;
        }
        let Ok(document) = fs::read_to_string(&path) else {
            continue;
        };
        if validate_document(&document, &path.display().to_string()).is_ok() {
            return Some(document);
        }
    }
    None
}

/// Resolves a saved encoding label to its JSON mapping document.
///
/// A shipped label (or alias) yields the bundled document. A custom label is
/// looked up in `dir` — or the default mappings folder when `dir` is `None` —
/// as `<label>.json`, `<label>`, or any `.json` file whose stem matches the
/// label case-insensitively, and then in the legacy folders. `None` means the
/// label selects nothing readable or valid.
#[must_use]
pub fn resolve_ansi_mapping_document(dir: Option<&Path>, encoding: &str) -> Option<String> {
    let trimmed = encoding.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(index) = builtin_ansi_encoding_index(trimmed) {
        return avro_core::ansi::builtin_encoding_json(BUILTIN_ANSI_ENCODINGS[index])
            .map(str::to_owned);
    }
    let source = Path::new(trimmed);
    if source.is_absolute() {
        let document = fs::read_to_string(source).ok()?;
        return validate_document(&document, &source.display().to_string())
            .ok()
            .map(|()| document);
    }
    let primary = dir
        .map(Path::to_path_buf)
        .or_else(default_ansi_mappings_dir);
    if let Some(dir) = &primary
        && let Some(document) = custom_document_in_dir(dir, trimmed)
    {
        return Some(document);
    }
    for legacy in legacy_ansi_mappings_dirs() {
        if let Some(document) = custom_document_in_dir(&legacy, trimmed) {
            return Some(document);
        }
    }
    None
}

/// Validates a mapping file and works out where it would be imported.
///
/// The menu label is the source file's stem; the copy is named `<label>.json`
/// in `dir`. A label that equals a shipped encoding is refused, so a custom
/// file can never shadow `V1` … `V7`.
///
/// # Errors
///
/// [`AnsiMappingError`] when the source cannot be read, is not a valid mapping
/// document, has no usable name, or names a shipped encoding.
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
    if builtin_ansi_encoding_index(&label).is_some() {
        return Err(AnsiMappingError::ReservedName(format!(
            "`{label}` is the name of a shipped encoding; rename the file before importing it"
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
/// behind. An existing custom mapping with the same label is replaced.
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

/// Writes the mapping an encoding label selects to `destination`.
///
/// # Errors
///
/// [`AnsiMappingError`] when the label selects no readable mapping or the
/// destination cannot be written.
pub fn export_ansi_mapping(
    encoding: &str,
    destination: &Path,
    dir: Option<&Path>,
) -> Result<(), AnsiMappingError> {
    let document = resolve_ansi_mapping_document(dir, encoding).ok_or_else(|| {
        AnsiMappingError::NotFound(format!("`{}` has no mapping to export", encoding.trim()))
    })?;
    write_atomic(destination, &document)
}

/// Deletes a custom mapping from `dir`.
///
/// Shipped encodings cannot be removed.
///
/// # Errors
///
/// [`AnsiMappingError`] when the label is shipped, has no custom file in `dir`
/// or the file cannot be removed.
pub fn remove_ansi_mapping(label: &str, dir: &Path) -> Result<PathBuf, AnsiMappingError> {
    let trimmed = label.trim();
    if builtin_ansi_encoding_index(trimmed).is_some() {
        return Err(AnsiMappingError::ReservedName(format!(
            "`{trimmed}` is a shipped encoding and cannot be deleted"
        )));
    }
    let record = list_custom_ansi_mappings(dir)
        .into_iter()
        .find(|record| record.label.eq_ignore_ascii_case(trimmed))
        .ok_or_else(|| {
            AnsiMappingError::NotFound(format!(
                "`{trimmed}` is not an imported encoding in `{}`",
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

/// The location and metadata shown by the Information command, if the label
/// selects a readable mapping.
#[must_use]
pub fn describe_ansi_mapping(encoding: &str, dir: Option<&Path>) -> Option<String> {
    let label = canonical_ansi_encoding(encoding);
    if label.is_empty() {
        return None;
    }
    let document = resolve_ansi_mapping_document(dir, &label)?;
    let metadata = metadata_of(&document);
    let mut lines = vec![label.clone()];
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
    if builtin_ansi_encoding_index(&label).is_some() {
        lines.push("Bundled built-in ANSI mapping.".to_owned());
    } else {
        let folder = dir
            .map(Path::to_path_buf)
            .or_else(default_ansi_mappings_dir);
        let path = folder
            .as_deref()
            .and_then(|folder| {
                list_custom_ansi_mappings(folder)
                    .into_iter()
                    .find(|record| record.label.eq_ignore_ascii_case(&label))
                    .and_then(|record| record.path)
            })
            .or_else(|| {
                legacy_ansi_mappings_dirs().into_iter().find_map(|folder| {
                    let candidate = folder.join(format!("{label}.json"));
                    candidate.is_file().then_some(candidate)
                })
            });
        if let Some(path) = path {
            lines.push(format!("Imported mapping: {}", path.display()));
        } else {
            lines.push("Imported mapping.".to_owned());
        }
    }
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn builtin_v1() -> String {
        avro_core::ansi::builtin_encoding_json("V1 (Avro & Bijoy 2003)")
            .expect("V1 is bundled")
            .to_owned()
    }

    #[test]
    fn the_shipped_labels_are_v1_to_v7_and_the_default_is_v2() {
        assert_eq!(BUILTIN_ANSI_ENCODINGS.len(), 7);
        assert!(BUILTIN_ANSI_ENCODINGS[0].starts_with("V1 "));
        assert!(BUILTIN_ANSI_ENCODINGS[6].starts_with("V7 "));
        assert_eq!(DEFAULT_ANSI_ENCODING, "V2 (Bijoy Modern)");
        assert_eq!(DEFAULT_ANSI_ENCODING_INDEX, 1);
        assert_eq!(
            builtin_ansi_encoding_label(DEFAULT_ANSI_ENCODING_INDEX),
            DEFAULT_ANSI_ENCODING
        );
        assert_eq!(builtin_ansi_encoding_label(99), DEFAULT_ANSI_ENCODING);
    }

    #[test]
    fn builtin_labels_ids_and_aliases_canonicalize_to_the_menu_label() {
        for (index, label) in BUILTIN_ANSI_ENCODINGS.iter().enumerate() {
            assert_eq!(builtin_ansi_encoding_index(label), Some(index), "{label}");
            assert_eq!(canonical_ansi_encoding(label), *label);
            let id = format!("v{}", index + 1);
            assert_eq!(builtin_ansi_encoding_index(&id), Some(index), "{id}");
            assert_eq!(canonical_ansi_encoding(&id), *label);
        }
        assert_eq!(builtin_ansi_encoding_index("V2 (bijoy modern)"), Some(1));
        assert_eq!(builtin_ansi_encoding_index("my-custom-mapping"), None);
        assert_eq!(
            canonical_ansi_encoding("  my-custom-mapping "),
            "my-custom-mapping"
        );
    }

    #[test]
    fn every_shipped_label_resolves_to_a_valid_document() {
        for label in BUILTIN_ANSI_ENCODINGS {
            let document = resolve_ansi_mapping_document(None, label).expect(label);
            assert!(document.contains("\"Metadata\""), "{label}");
            assert!(avro_core::ansi::load_encoding_from_json(&document).is_ok());
        }
        let default = resolve_ansi_mapping_document(None, DEFAULT_ANSI_ENCODING).expect("default");
        assert!(default.contains("V2"));
    }

    #[test]
    fn an_imported_mapping_is_listed_resolved_exported_and_removed() {
        let dir = temp_dir("import");
        let source_dir = temp_dir("source");
        let source = source_dir.join("My Custom Encoding.json");
        fs::write(&source, builtin_v1()).expect("source");

        let plan = plan_import_ansi_mapping(&source, &dir).expect("plan");
        assert_eq!(plan.label, "My Custom Encoding");
        assert_eq!(plan.destination, dir.join("My Custom Encoding.json"));
        assert!(!plan.metadata.encoding.is_empty());

        let record = import_ansi_mapping(&source, &dir).expect("import");
        assert_eq!(record.label, "My Custom Encoding");
        assert!(!record.built_in);
        assert_eq!(record.path.as_deref(), Some(plan.destination.as_path()));
        assert!(plan.destination.is_file());

        let labels = ansi_mapping_labels(Some(&dir));
        assert_eq!(labels.len(), 8);
        assert_eq!(&labels[..7], &BUILTIN_ANSI_ENCODINGS);
        assert_eq!(labels[7], "My Custom Encoding");

        let resolved = resolve_ansi_mapping_document(Some(&dir), "My Custom Encoding")
            .expect("custom resolves");
        assert_eq!(resolved, builtin_v1());
        assert_eq!(
            resolve_ansi_mapping_document(Some(&dir), "my custom encoding").as_deref(),
            Some(builtin_v1().as_str())
        );
        assert!(resolve_ansi_mapping_document(Some(&dir), "No Such Encoding").is_none());

        let destination = source_dir.join("exported.json");
        export_ansi_mapping("My Custom Encoding", &destination, Some(&dir)).expect("export");
        assert_eq!(
            fs::read_to_string(&destination).expect("text"),
            builtin_v1()
        );

        let description = describe_ansi_mapping("My Custom Encoding", Some(&dir)).expect("info");
        assert!(description.contains("My Custom Encoding"));
        assert!(description.contains("Imported mapping:"));
        assert!(
            describe_ansi_mapping("V2 (Bijoy Modern)", Some(&dir))
                .expect("builtin info")
                .contains("Bundled built-in ANSI mapping.")
        );

        let removed = remove_ansi_mapping("My Custom Encoding", &dir).expect("remove");
        assert_eq!(removed, plan.destination);
        assert!(!plan.destination.exists());
        assert!(remove_ansi_mapping("My Custom Encoding", &dir).is_err());

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&source_dir);
    }

    #[test]
    fn an_imported_mapping_may_not_shadow_a_shipped_encoding() {
        let dir = temp_dir("reserved");
        let source_dir = temp_dir("reserved-source");
        let source = source_dir.join("V2 (Bijoy Modern).json");
        fs::write(&source, builtin_v1()).expect("source");
        let error = plan_import_ansi_mapping(&source, &dir).expect_err("reserved");
        assert!(
            matches!(error, AnsiMappingError::ReservedName(_)),
            "{error}"
        );
        assert!(!dir.join("V2 (Bijoy Modern).json").exists());

        let builtin_source = source_dir.join("V1 (Avro & Bijoy 2003).json");
        fs::write(&builtin_source, builtin_v1()).expect("source");
        assert!(matches!(
            plan_import_ansi_mapping(&builtin_source, &dir),
            Err(AnsiMappingError::ReservedName(_))
        ));
        assert!(matches!(
            remove_ansi_mapping("V2 (Bijoy Modern)", &dir),
            Err(AnsiMappingError::ReservedName(_))
        ));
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
        assert!(list_custom_ansi_mappings(&dir).is_empty());
        assert!(import_ansi_mapping(&dir.join("missing.json"), &dir).is_err());
        fs::write(&source, "not json at all").expect("write");
        assert!(matches!(
            plan_import_ansi_mapping(&source, &dir),
            Err(AnsiMappingError::Invalid(_))
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_listed_custom_mapping_uses_its_file_stem_as_label() {
        let dir = temp_dir("list");
        fs::write(dir.join("zeta.json"), builtin_v1()).expect("write");
        fs::write(dir.join("Alpha.json"), builtin_v1()).expect("write");
        fs::write(dir.join("notes.txt"), "ignored").expect("write");
        let records = list_custom_ansi_mappings(&dir);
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
