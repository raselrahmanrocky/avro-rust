//! An ANSI mapping file (`Ansi V1` … `Ansi V7`), the way the shipped app loads
//! one.
//!
//! Avro has no compiled-in version picker: `uAnsiEngineManager` parses a
//! mapping file and the converter's whole table becomes that file's. The seven
//! files live in the app's `assets` folder, and each one holds the registered
//! glyphs plus the replacement lists the conversion stages apply.
//!
//! This module parses the parts of that format the port's stages read today:
//! `Constants` (every `A_…` name and the ANSI text it stands for) and the three
//! replacement lists `PreReplacements`, `FullFormReplacements` and
//! `PostReplacements`. Section values are written in the format's own notation:
//! `#$09E6` is a code point, `#{A_UKar1}` is another constant, and anything
//! else stands for itself.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value;

use crate::bijoy2000_table::REGISTRY;

/// Why a mapping file could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MappingError {
    /// The file is not JSON.
    Json(String),
    /// The file parses but has no `Constants` object.
    NoConstants,
    /// A constant's `Value` or `UnicodeKey` is not a string.
    BadConstant(String),
}

impl std::fmt::Display for MappingError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(message) => write!(formatter, "not a mapping file: {message}"),
            Self::NoConstants => write!(formatter, "no Constants section"),
            Self::BadConstant(name) => write!(formatter, "constant {name} is not a string"),
        }
    }
}

impl std::error::Error for MappingError {}

/// One registered glyph of a mapping file.
#[derive(Debug, Clone)]
pub struct Constant {
    /// The registry name, `A_UKar1`.
    pub name: String,
    /// The registry category, `VowelsAndKars`.
    pub category: String,
    /// The Bengali text the row stands for, decoded.
    pub bengali: String,
    /// The ANSI text the row converts to, decoded.
    pub ansi: String,
}

/// One replacement row: `(from, to)` in the mapping's own notation, decoded.
pub type Replacement = (String, String);

/// A parsed mapping file.
#[derive(Debug, Clone, Default)]
pub struct Mapping {
    /// `Metadata.Encoding`, e.g. `ANSI V7 (Proshika Shabda-AdarshaLipi)`.
    pub encoding: String,
    constants: Vec<Constant>,
    by_name: HashMap<String, usize>,
    /// `PreReplacements`: applied before every stage.
    pub pre_replacements: Vec<Replacement>,
    /// `FullFormReplacements`: the full forms the converter dialog collapses.
    pub full_form_replacements: Vec<Replacement>,
    /// `PostReplacements`: applied after the stages.
    pub post_replacements: Vec<Replacement>,
}

impl Mapping {
    /// The built-in table: what the app converts with when no file is loaded.
    pub fn builtin() -> &'static Self {
        static BUILTIN: OnceLock<Mapping> = OnceLock::new();
        BUILTIN.get_or_init(|| {
            let constants = REGISTRY
                .iter()
                .map(|(name, category, bengali, ansi)| Constant {
                    name: (*name).to_owned(),
                    category: (*category).to_owned(),
                    bengali: (*bengali).to_owned(),
                    ansi: (*ansi).to_owned(),
                })
                .collect::<Vec<_>>();
            Self {
                encoding: String::from("built-in"),
                by_name: constants
                    .iter()
                    .enumerate()
                    .map(|(index, row)| (row.name.clone(), index))
                    .collect(),
                constants,
                ..Self::default()
            }
        })
    }

    /// The replacement rows `PrepareActiveReplacements` derives from the
    /// registry: numbers, three symbols, four special consonants and every
    /// full form, longest key first.
    #[must_use]
    pub fn derived_full_forms(&self) -> Vec<Replacement> {
        let mut rows: Vec<Replacement> = self
            .constants
            .iter()
            .filter_map(|row| {
                if row.bengali.is_empty() || row.ansi.is_empty() {
                    return None;
                }
                let keep = match row.category.as_str() {
                    "Numbers" => true,
                    "Symbols" => {
                        matches!(row.name.as_str(), "A_Taka" | "A_Dari" | "A_DoubleDanda")
                    }
                    "Consonants" => matches!(
                        row.name.as_str(),
                        "A_Khandata" | "A_Anushar" | "A_Bisharga" | "A_Chandra"
                    ),
                    "FullForms" => true,
                    _ => false,
                };
                let bengali: String = row
                    .bengali
                    .chars()
                    .take_while(|c| !matches!(c, ' ' | '(' | '-'))
                    .collect();
                keep.then(|| (bengali.trim().to_owned(), row.ansi.clone()))
            })
            .collect();
        // Longest match first; on a tie the ra-phala forms go last.
        rows.sort_by(|left, right| {
            right
                .0
                .chars()
                .count()
                .cmp(&left.0.chars().count())
                .then_with(|| {
                    let left_ra = left.0.ends_with('\u{9b0}');
                    let right_ra = right.0.ends_with('\u{9b0}');
                    right_ra.cmp(&left_ra)
                })
        });
        rows
    }

    /// The ANSI text a registered name stands for; `""` when the file has no
    /// such row (a mapping may drop glyphs the built-in table has).
    #[must_use]
    pub fn glyph(&self, name: &str) -> &str {
        self.by_name
            .get(name)
            .map_or("", |index| self.constants[*index].ansi.as_str())
    }

    /// Every registered constant, in file order.
    #[must_use]
    pub fn constants(&self) -> &[Constant] {
        &self.constants
    }

    /// Parses a mapping file's JSON.
    ///
    /// # Errors
    ///
    /// Returns [`MappingError`] when the text is not a mapping file.
    pub fn from_json(text: &str) -> Result<Self, MappingError> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let doc: Value =
            serde_json::from_str(text).map_err(|error| MappingError::Json(error.to_string()))?;

        let encoding = doc
            .get("Metadata")
            .and_then(|meta| meta.get("Encoding"))
            .and_then(Value::as_str)
            .unwrap_or("mapping")
            .to_owned();

        let sections = doc
            .get("Constants")
            .and_then(Value::as_object)
            .ok_or(MappingError::NoConstants)?;

        let mut constant_rows: Vec<Constant> = Vec::new();
        for (category, group) in sections {
            let Some(group) = group.as_object() else {
                continue;
            };
            for (name, entry) in group {
                // A group may carry a placeholder row with no glyph at all
                // (`A_Reph` in `FirstHalfForms`); the defined row elsewhere is
                // the one a stage asks for.
                let text = |field: &str| entry.get(field).and_then(Value::as_str).unwrap_or("");
                let unicode_key = text("UnicodeKey");
                let ansi = text("Value");
                if unicode_key.is_empty() && ansi.is_empty() {
                    continue;
                }
                if constant_rows.iter().any(|row| row.name == *name) {
                    continue;
                }
                let bengali = decode(unicode_key, &constant_rows);
                constant_rows.push(Constant {
                    name: name.clone(),
                    category: category.clone(),
                    bengali,
                    ansi: decode(ansi, &constant_rows),
                });
            }
        }

        let mut mapping = Self {
            encoding,
            by_name: constant_rows
                .iter()
                .enumerate()
                .map(|(index, row)| (row.name.clone(), index))
                .collect(),
            constants: constant_rows,
            ..Self::default()
        };
        mapping.pre_replacements = replacements(&doc, "PreReplacements", &mapping);
        mapping.full_form_replacements = replacements(&doc, "FullFormReplacements", &mapping);
        mapping.post_replacements = replacements(&doc, "PostReplacements", &mapping);
        Ok(mapping)
    }
}

/// Decodes the format's value notation: `#$XXXX` code points, `#{A_Name}`
/// constant references, anything else literally.
fn decode(value: &str, known: &[Constant]) -> String {
    let mut out = String::with_capacity(value.len());
    let chars: Vec<char> = value.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '#' {
            if chars.get(index + 1) == Some(&'$') {
                // `#$0031` and `#$31` are the same character; the file uses
                // both spellings.
                let hex: String = chars[index + 2..]
                    .iter()
                    .take(4)
                    .take_while(|c| c.is_ascii_hexdigit())
                    .collect();
                if !hex.is_empty() {
                    if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        out.push(ch);
                        index += 2 + hex.len();
                        continue;
                    }
                }
            } else if chars.get(index + 1) == Some(&'{') {
                if let Some(end) = chars[index + 2..].iter().position(|c| *c == '}') {
                    let name: String = chars[index + 2..index + 2 + end].iter().collect();
                    if let Some(row) = known.iter().find(|row| row.name == name) {
                        out.push_str(&row.ansi);
                    }
                    index += 2 + end + 1;
                    continue;
                }
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

/// One of the three `[…Replacements]` arrays.
fn replacements(doc: &Value, section: &str, mapping: &Mapping) -> Vec<Replacement> {
    let Some(rows) = doc.get(section).and_then(Value::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let key = row.get("Key").and_then(Value::as_str)?;
            let value = row.get("Value").and_then(Value::as_str)?;
            Some((
                decode(key, &mapping.constants),
                decode(value, &mapping.constants),
            ))
        })
        .collect()
}
