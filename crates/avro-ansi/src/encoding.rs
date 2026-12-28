//! The data-driven ANSI encoding model (R-D61, R-D63).
//!
//! Avro's ANSI encoding definitions are external JSON documents, the way the
//! original app keeps them: they live beside the executable (or in the user's
//! profile folder) and are read at runtime, never compiled in. This module
//! parses one of those documents into a typed [`AnsiEncodingDefinition`] and
//! runs the conversion pipeline from it.
//!
//! The JSON format is the original's: `Metadata`, `Constants` (every `A_…`
//! name, in the file's own `#$XXXX` / `#{A_Name}` notation), the three
//! replacement lists (`PreReplacements`, `FullFormReplacements`,
//! `PostReplacements`), `VowelRules`, `ConsonantGroups`, `RaPhalaGroups`,
//! `RfolaRules`, `KarCorrections` and `GroupKarCorrections`. `plan.md` maps each
//! section to the stage that runs it. A document whose
//! notation does not resolve — an unknown `#{Macro}` or a malformed `#$XXXX` —
//! is refused instead of silently producing garbage glyphs.
//!
//! Conversion reuses the Delphi-port pipeline ([`crate::delphi`]) with the
//! document's tables: [`AnsiEncodingDefinition::convert`] is the typing
//! (engine) path and [`AnsiEncodingDefinition::convert_document`] the prepared
//! converter path, exactly as the shipped app separates them.

use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::sync::OnceLock;

use serde_json::Value;

use crate::delphi;
use crate::mapping::{Mapping, MappingError};

/// The label the picker shows when no mapping file is installed.
///
/// The definitions are external assets (R-D63), so a fresh install has an
/// empty mappings folder. The picker then offers this one row, and selecting
/// it runs [`fallback_encoding`]: the compiled ANSI V2 (Bijoy Modern) table.
pub const DEFAULT_ENCODING: &str = "Default";

/// Whether `label` names the compiled fallback row rather than a file.
///
/// Accepts the menu label and the `default` spelling a settings file may
/// carry, so an old profile that stored `"Default"` keeps meaning the same
/// table.
#[must_use]
pub fn is_default_encoding(label: &str) -> bool {
    label.trim().eq_ignore_ascii_case(DEFAULT_ENCODING) || label.trim().is_empty()
}

/// The metadata block of an ANSI encoding document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    /// `Metadata.Encoding`, the human name of the table.
    pub encoding: String,
    /// `Metadata.Type` (normally `ANSI Encoding`).
    pub kind: String,
    /// `Metadata.Version`.
    pub version: String,
    /// `Metadata.Company`.
    pub company: String,
    /// `Metadata.Developer`.
    pub developer: String,
    /// `Metadata.Modified By`.
    pub modified_by: String,
    /// `Metadata.Suggested Font`.
    pub suggested_font: String,
}

/// One registered glyph of the document: the resolved ANSI bytes a constant
/// stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Constant {
    /// The registry name, `A_UKar1`.
    pub name: String,
    /// The registry category, `VowelsAndKars`, `FullForms`, …
    pub category: String,
    /// The ANSI text the row converts to, with `#$`/`#{…}` resolved.
    pub value: String,
}

/// One replacement row: `(key, value)` in the mapping's own notation, decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplacementRule {
    /// The key the stage searches for, decoded.
    pub key: String,
    /// The text it is replaced with, decoded.
    pub value: String,
}

/// One `VowelRules[kar].mappings` entry: which cluster a kar reacts to and
/// which form it takes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VowelMappingConfig {
    /// A consonant, or the name of a `ConsonantGroups`/`RaPhalaGroups` group.
    pub consonants: String,
    /// The glyph text the kar becomes.
    pub value: String,
    /// The alternate form a backspace-toggle selects.
    pub alt: String,
    /// `toggle: "backspace"` — the alternate form is reachable by backspacing.
    pub toggle_backspace: bool,
    /// `0` = match the whole cluster, `1` = match only its last character.
    pub match_mode: u8,
    /// `pre` or `post`; empty means the main pass.
    pub process: String,
}

/// `VowelRules[<kar>]`: the forms a u/u-u/rri kar takes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VowelRuleConfig {
    /// The kar the rule is about, decoded (`ু`, `ূ`, `ৃ`).
    pub kar: String,
    /// The form with no matching consonant in front of it.
    pub default: String,
    /// The rule-level `toggle` value.
    pub toggle: String,
    /// `true` when `toggle` is `"backspace"`.
    pub toggle_backspace: bool,
    /// The forms the cluster picks.
    pub mappings: Vec<VowelMappingConfig>,
}

/// `RaPhalaGroups`: group name → ANSI glyph texts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RaPhalaGroups {
    /// The groups, keyed by name.
    pub groups: HashMap<String, Vec<String>>,
}

/// One `RfolaRules` entry: which conjunct gets which r-phala glyph.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RfolaRule {
    /// The `ConsonantGroups` group whose tail must match.
    pub consonants: String,
    /// The r-phala glyph text.
    pub value: String,
    /// The glyph when the consonant is a half form.
    pub half_value: String,
    /// How much of the output the rule replaces; `> 2` also takes the
    /// consonant before the r-phala.
    pub replace_len: usize,
    /// A group the third character back must belong to, for the variant.
    pub context_group: String,
    /// The glyph the context variant picks.
    pub context_value: String,
}

/// One `KarCorrections` entry: a glyph and the kar after it that it changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KarCorrection {
    /// The glyph in front of the kar.
    pub char_str: String,
    /// The kar the correction replaces.
    pub from: String,
    /// The kar it becomes.
    pub to: String,
}

/// One `GroupKarCorrections` entry: a `RaPhalaGroups` group whose members
/// change the kar next to them.
///
/// The row is applied as post replacements, once per group member and in both
/// orders (`member + from` and `from + member`), exactly as
/// `LoadAnsiMappingFromJSON` expands it. The pipeline holds those expansions;
/// this type is the document's own view of the row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroupKarCorrection {
    /// The `RaPhalaGroups` group that supplies the members.
    pub group: String,
    /// The kar the member is followed by.
    pub from: String,
    /// The kar it becomes.
    pub to: String,
}

/// A parsed ANSI encoding definition.
///
/// The public fields are the typed document the task's schema names; the
/// private [`Mapping`] behind them is what the conversion pipeline actually
/// runs, so a definition converts the way the shipped app's engine converts.
#[derive(Debug, Clone)]
pub struct AnsiEncodingDefinition {
    /// `Metadata`.
    pub metadata: Metadata,
    /// Every registered constant, in file order.
    pub constants: Vec<Constant>,
    /// `PreReplacements`: applied before every stage.
    pub pre_replacements: Vec<ReplacementRule>,
    /// `FullFormReplacements`: the full forms the converter dialog collapses.
    pub full_form_replacements: Vec<ReplacementRule>,
    /// `PostReplacements`: applied after the stages.
    pub post_replacements: Vec<ReplacementRule>,
    /// `VowelRules`: per-kar cluster rules, keyed by the kar.
    pub vowel_rules: HashMap<String, VowelRuleConfig>,
    /// `ConsonantGroups`: group name → Unicode cluster texts.
    pub consonant_groups: HashMap<String, Vec<String>>,
    /// `RaPhalaGroups`: group name → ANSI glyph texts.
    pub raphala_groups: RaPhalaGroups,
    /// `RfolaRules`: the r-phala choices, in the file's order.
    pub rfola_rules: Vec<RfolaRule>,
    /// `KarCorrections`: the post-pass kar fixes.
    pub kar_corrections: Vec<KarCorrection>,
    /// `GroupKarCorrections`: the group-wide kar fixes, expanded into the
    /// post-replacement list the pipeline runs.
    pub group_kar_corrections: Vec<GroupKarCorrection>,
    /// The converter's tables for this document.
    mapping: Mapping,
}

/// Why an ANSI encoding document could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnsiLoadError {
    /// The text is not a JSON object.
    Json(String),
    /// The document parses but has no `Constants` object.
    NoConstants,
    /// A constant or rule value has no known name for its `#{…}` reference.
    UnknownMacro(String),
    /// A `#$XXXX` notation is not a valid code point.
    BadHex(String),
    /// The underlying mapping parser refused the document.
    Mapping(String),
    /// The requested encoding is not one of the seven shipped documents.
    UnknownEncoding(String),
    /// The mapping file could not be read from disk.
    Io(String),
}

impl fmt::Display for AnsiLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(message) => write!(formatter, "not an ANSI encoding document: {message}"),
            Self::NoConstants => write!(formatter, "no Constants section"),
            Self::UnknownMacro(name) => {
                write!(formatter, "unresolved constant reference `{name}`")
            }
            Self::BadHex(hex) => write!(formatter, "malformed code point `{hex}`"),
            Self::Mapping(message) => write!(formatter, "mapping parse failed: {message}"),
            Self::UnknownEncoding(name) => write!(formatter, "unknown ANSI encoding `{name}`"),
            Self::Io(message) => write!(formatter, "the mapping file could not be read: {message}"),
        }
    }
}

impl std::error::Error for AnsiLoadError {}

impl From<MappingError> for AnsiLoadError {
    fn from(error: MappingError) -> Self {
        Self::Mapping(error.to_string())
    }
}

impl AnsiEncodingDefinition {
    /// Converts `text` the way the typing engines convert it: a mapping file
    /// fills the full-form tables, so conjuncts collapse to the file's glyphs.
    #[must_use]
    pub fn convert(&self, text: &str) -> String {
        delphi::convert_engine_with(&self.mapping, text)
    }

    /// Converts `text` the way the converter dialog converts it (the prepared
    /// path with every table-driven stage active).
    #[must_use]
    pub fn convert_document(&self, text: &str) -> String {
        delphi::convert_with(&self.mapping, text)
    }
}

/// Reads and parses one mapping file from disk.
///
/// The definitions are external, proprietary assets (R-D63), so nothing here
/// is compiled in: a shell points this at the file it found beside the
/// executable or in the user's profile folder.
///
/// # Errors
///
/// [`AnsiLoadError::Io`] when the file cannot be read, or the parse errors
/// [`load_encoding_from_json`] reports.
pub fn load_ansi_encoding_from_path<P: AsRef<Path>>(
    path: P,
) -> Result<AnsiEncodingDefinition, AnsiLoadError> {
    let path = path.as_ref();
    let content = std::fs::read_to_string(path)
        .map_err(|error| AnsiLoadError::Io(format!("{}: {error}", path.display())))?;
    load_encoding_from_json(&content)
}

/// The compiled-in fallback definition: the ANSI V2 (Bijoy Modern / SutonnyMJ)
/// table, used when no mapping file is installed.
///
/// An empty package — or a profile whose mappings folder was never populated —
/// must still type ANSI rather than lose the mode, so the binary carries the
/// ANSI V2 (Bijoy Modern) definition (`crate::fallback_data`) and parses it
/// with the same pipeline as any external mapping file. It is the table the
/// `Default` row runs when no document is on disk.
#[must_use]
pub fn fallback_encoding() -> AnsiEncodingDefinition {
    static FALLBACK: OnceLock<AnsiEncodingDefinition> = OnceLock::new();
    FALLBACK
        .get_or_init(|| {
            load_encoding_from_json(crate::fallback_data::FALLBACK_ENCODING_JSON)
                .expect("the embedded ANSI V2 (Bijoy Modern) fallback definition parses")
        })
        .clone()
}

/// Parses an ANSI encoding document.
///
/// # Errors
///
/// [`AnsiLoadError`] when the text is not a mapping document, has no
/// `Constants` section, or uses `#$`/`#{…}` notation that cannot be resolved.
pub fn load_encoding_from_json(json: &str) -> Result<AnsiEncodingDefinition, AnsiLoadError> {
    let json = json.strip_prefix('\u{feff}').unwrap_or(json);
    let doc: Value =
        serde_json::from_str(json).map_err(|error| AnsiLoadError::Json(error.to_string()))?;
    let sections = doc
        .get("Constants")
        .and_then(Value::as_object)
        .ok_or(AnsiLoadError::NoConstants)?;

    // Build the converter's tables first: it resolves `#$`/`#{…}` the same way
    // and refuses a document with no usable rules.
    let mapping = Mapping::from_json(json)?;
    let known = mapping.constants();

    let metadata = metadata_of(&doc);
    let mut constants = Vec::new();
    for (category, group) in sections {
        let Some(group) = group.as_object() else {
            continue;
        };
        for (name, entry) in group {
            let value = entry.get("Value").and_then(Value::as_str).unwrap_or("");
            if value.is_empty() {
                continue;
            }
            constants.push(Constant {
                name: name.clone(),
                category: category.clone(),
                value: decode_checked(value, known)?,
            });
        }
    }

    Ok(AnsiEncodingDefinition {
        metadata,
        constants,
        pre_replacements: replacement_list(&doc, "PreReplacements", known)?,
        full_form_replacements: replacement_list(&doc, "FullFormReplacements", known)?,
        post_replacements: replacement_list(&doc, "PostReplacements", known)?,
        vowel_rules: vowel_rules(&doc, known)?,
        consonant_groups: groups(&doc, "ConsonantGroups", known)?,
        raphala_groups: RaPhalaGroups {
            groups: groups(&doc, "RaPhalaGroups", known)?,
        },
        rfola_rules: rfola_rules(&doc, known)?,
        kar_corrections: kar_corrections(&doc, known)?,
        group_kar_corrections: group_kar_corrections(&doc, known)?,
        mapping,
    })
}

/// The metadata block of a mapping document, or empty fields when it has none.
fn metadata_of(doc: &Value) -> Metadata {
    let Some(metadata) = doc.get("Metadata").and_then(Value::as_object) else {
        return Metadata::default();
    };
    let text = |key: &str| {
        metadata
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    Metadata {
        encoding: text("Encoding"),
        kind: text("Type"),
        version: text("Version"),
        company: text("Company"),
        developer: text("Developer"),
        modified_by: text("Modified By"),
        suggested_font: text("Suggested Font"),
    }
}

/// Decodes the format's value notation, refusing unresolved references.
///
/// `#$XXXX` is a code point, `#{A_Name}` is another constant's ANSI value, and
/// anything else stands for itself. A reference to a name the document does
/// not define, or a `#$` that is not a valid code point, is an error rather
/// than a silent literal.
fn decode_checked(
    value: &str,
    known: &[crate::mapping::Constant],
) -> Result<String, AnsiLoadError> {
    let mut out = String::with_capacity(value.len());
    let chars: Vec<char> = value.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '#' {
            if chars.get(index + 1) == Some(&'$') {
                let hex: String = chars[index + 2..]
                    .iter()
                    .take(4)
                    .take_while(|c| c.is_ascii_hexdigit())
                    .collect();
                if hex.is_empty() {
                    return Err(AnsiLoadError::BadHex(value.to_owned()));
                }
                let code = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32);
                let Some(code) = code else {
                    return Err(AnsiLoadError::BadHex(value.to_owned()));
                };
                out.push(code);
                index += 2 + hex.len();
                continue;
            }
            if chars.get(index + 1) == Some(&'{') {
                let Some(end) = chars[index + 2..].iter().position(|c| *c == '}') else {
                    return Err(AnsiLoadError::BadHex(value.to_owned()));
                };
                let name: String = chars[index + 2..index + 2 + end].iter().collect();
                let row = known
                    .iter()
                    .find(|row| row.name == name)
                    .ok_or_else(|| AnsiLoadError::UnknownMacro(format!("#{{{name}}}")))?;
                out.push_str(&row.ansi);
                index += 2 + end + 1;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    Ok(out)
}

/// One of the three `[…Replacements]` arrays.
fn replacement_list(
    doc: &Value,
    section: &str,
    known: &[crate::mapping::Constant],
) -> Result<Vec<ReplacementRule>, AnsiLoadError> {
    let Some(rows) = doc.get(section).and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    rows.iter()
        .map(|row| {
            let key = row.get("Key").and_then(Value::as_str).unwrap_or_default();
            let value = row.get("Value").and_then(Value::as_str).unwrap_or_default();
            Ok(ReplacementRule {
                key: decode_checked(key, known)?,
                value: decode_checked(value, known)?,
            })
        })
        .collect()
}

/// `VowelRules`: `{ "<kar>": { "default": …, "mappings": [ … ] } }`.
fn vowel_rules(
    doc: &Value,
    known: &[crate::mapping::Constant],
) -> Result<HashMap<String, VowelRuleConfig>, AnsiLoadError> {
    let Some(rules) = doc.get("VowelRules").and_then(Value::as_object) else {
        return Ok(HashMap::new());
    };
    let text = |value: &Value, field: &str| -> Result<String, AnsiLoadError> {
        value
            .get(field)
            .and_then(Value::as_str)
            .map(|raw| decode_checked(raw, known))
            .transpose()
            .map(|decoded| decoded.unwrap_or_default())
    };
    rules
        .iter()
        .map(|(kar, rule)| {
            let kar = decode_checked(kar, known)?;
            let mappings = rule
                .get("mappings")
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .map(|row| {
                            Ok(VowelMappingConfig {
                                consonants: text(row, "consonants")?,
                                value: text(row, "value")?,
                                alt: text(row, "alt")?,
                                toggle_backspace: row
                                    .get("toggle")
                                    .and_then(Value::as_str)
                                    .is_some_and(|toggle| toggle == "backspace"),
                                match_mode: match row.get("matchMode") {
                                    Some(Value::Number(number)) => number
                                        .as_u64()
                                        .map_or(0, |mode| u8::try_from(mode).unwrap_or(0)),
                                    Some(Value::String(mode)) => mode.parse().unwrap_or(0),
                                    _ => 0,
                                },
                                process: text(row, "process")?.to_lowercase(),
                            })
                        })
                        .collect::<Result<Vec<_>, AnsiLoadError>>()
                })
                .unwrap_or_else(|| Ok(Vec::new()))?;
            Ok((
                kar.clone(),
                VowelRuleConfig {
                    kar,
                    default: text(rule, "default")?,
                    toggle: text(rule, "toggle")?,
                    toggle_backspace: text(rule, "toggle")? == "backspace",
                    mappings,
                },
            ))
        })
        .collect::<Result<HashMap<_, _>, AnsiLoadError>>()
}

/// `RfolaRules`: an array of tail-match rules, in the file's order.
fn rfola_rules(
    doc: &Value,
    known: &[crate::mapping::Constant],
) -> Result<Vec<RfolaRule>, AnsiLoadError> {
    let Some(rows) = doc.get("RfolaRules").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    rows.iter()
        .map(|row| {
            let text = |field: &str| -> Result<String, AnsiLoadError> {
                row.get(field)
                    .and_then(Value::as_str)
                    .map(|raw| decode_checked(raw, known))
                    .transpose()
                    .map(|decoded| decoded.unwrap_or_default())
            };
            Ok(RfolaRule {
                consonants: text("consonants")?,
                value: text("value")?,
                half_value: text("halfValue")?,
                replace_len: row
                    .get("replaceLen")
                    .and_then(Value::as_u64)
                    .map_or(2, |len| len as usize),
                context_group: text("contextGroup")?,
                context_value: text("contextValue")?,
            })
        })
        .collect()
}

/// `KarCorrections`: `{ "char": …, "from": …, "to": … }` rows.
fn kar_corrections(
    doc: &Value,
    known: &[crate::mapping::Constant],
) -> Result<Vec<KarCorrection>, AnsiLoadError> {
    let Some(rows) = doc.get("KarCorrections").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    rows.iter()
        .map(|row| {
            let text = |field: &str| -> Result<String, AnsiLoadError> {
                row.get(field)
                    .and_then(Value::as_str)
                    .map(|raw| decode_checked(raw, known))
                    .transpose()
                    .map(|decoded| decoded.unwrap_or_default())
            };
            Ok(KarCorrection {
                char_str: text("char")?,
                from: text("from")?,
                to: text("to")?,
            })
        })
        .collect()
}

/// `GroupKarCorrections`: `{ "group": …, "from": …, "to": … }` rows.
fn group_kar_corrections(
    doc: &Value,
    known: &[crate::mapping::Constant],
) -> Result<Vec<GroupKarCorrection>, AnsiLoadError> {
    let Some(rows) = doc.get("GroupKarCorrections").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    rows.iter()
        .map(|row| {
            let text = |field: &str| -> Result<String, AnsiLoadError> {
                row.get(field)
                    .and_then(Value::as_str)
                    .map(|raw| decode_checked(raw, known))
                    .transpose()
                    .map(|decoded| decoded.unwrap_or_default())
            };
            Ok(GroupKarCorrection {
                group: text("group")?,
                from: text("from")?,
                to: text("to")?,
            })
        })
        .collect()
}

/// `ConsonantGroups` / `RaPhalaGroups`: `{ "<group>": [ "<entry>", … ] }`.
fn groups(
    doc: &Value,
    section: &str,
    known: &[crate::mapping::Constant],
) -> Result<HashMap<String, Vec<String>>, AnsiLoadError> {
    let Some(groups) = doc.get(section).and_then(Value::as_object) else {
        return Ok(HashMap::new());
    };
    groups
        .iter()
        .map(|(name, entries)| {
            let entries = entries
                .as_array()
                .map(|rows| {
                    rows.iter()
                        .filter_map(Value::as_str)
                        .map(|raw| decode_checked(raw, known))
                        .collect::<Result<Vec<_>, _>>()
                })
                .unwrap_or_else(|| Ok(Vec::new()))?;
            Ok((name.clone(), entries))
        })
        .collect()
}
