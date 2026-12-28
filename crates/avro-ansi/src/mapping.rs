//! An ANSI mapping file (`Ansi V1` … `Ansi V7`), the way the shipped app loads
//! one.
//!
//! Avro has no compiled-in version picker: `uAnsiEngineManager` parses a
//! mapping file and the converter's whole table becomes that file's. The seven
//! files live in the app's `assets` folder, and each one holds the registered
//! glyphs plus the replacement lists the conversion stages apply.
//!
//! This module parses every section of that format: `Constants` (every `A_…`
//! name and the ANSI text it stands for), the three replacement lists
//! `PreReplacements`, `FullFormReplacements` and `PostReplacements`, the vowel,
//! r-phala and consonant-group rules (`VowelRules`, `RfolaRules`,
//! `ConsonantGroups`, `RaPhalaGroups`), `KarCorrections` and
//! `GroupKarCorrections`. `plan.md` maps each one to the stage that runs it.
//! Section values are written in the format's own notation: `#$09E6` is a code
//! point, `#{A_UKar1}` is another constant, and anything else stands for
//! itself.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value;

use crate::bijoy2000_table::REGISTRY;

/// Why a mapping file could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MappingError {
    /// The text is not a mapping file.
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

/// One `VowelRules[kar].mappings` entry: which cluster a kar reacts to and
/// which form it takes.
#[derive(Debug, Clone, Default)]
pub struct VowelMapping {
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
#[derive(Debug, Clone, Default)]
pub struct VowelRule {
    /// The kar the rule is about, decoded (`ু`, `ূ`, `ৃ`).
    pub kar: String,
    /// The form with no matching consonant in front of it.
    pub default: String,
    /// The rule-level `toggle` value. Only `backspace` enables a backspace
    /// toggle; a single-shot conversion has no toggle state, so this is kept
    /// for schema completeness and the mapping's own `toggle` decides.
    pub toggle: String,
    /// `true` when `toggle` is `"backspace"`.
    pub toggle_backspace: bool,
    /// The forms the cluster picks.
    pub mappings: Vec<VowelMapping>,
}

/// One `RfolaRules` entry: which conjunct gets which r-phala glyph.
#[derive(Debug, Clone, Default)]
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
    /// The `contextReplaceLen` field. Delphi parses it and never reads it
    /// (`MatchRfola` takes `0` for the context match), so the port keeps the
    /// value but behaves the same way.
    pub context_replace_len: usize,
}

/// One `GroupKarCorrections` entry: a `RaPhalaGroups` group whose members change
/// the kar that follows them (or precedes them).
///
/// The parser expands every row into the post-replacement list, the way
/// `LoadAnsiMappingFromJSON` appends to `CustomPostReplacements`.
#[derive(Debug, Clone, Default)]
pub struct GroupKarCorrection {
    /// The `RaPhalaGroups` group whose members are rewritten.
    pub group: String,
    /// The kar the member is followed by.
    pub from: String,
    /// The kar it becomes.
    pub to: String,
}

/// One `KarCorrections` entry: a glyph and the kar after it that it changes.
#[derive(Debug, Clone, Default)]
pub struct KarCorrection {
    /// The glyph in front of the kar.
    pub char_str: String,
    /// The kar the correction replaces.
    pub from: String,
    /// The kar it becomes.
    pub to: String,
}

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
    /// `VowelRules`: the per-kar cluster rules.
    pub vowel_rules: Vec<VowelRule>,
    /// `RfolaRules`: the r-phala choices, in the file's order.
    pub rfola_rules: Vec<RfolaRule>,
    /// `KarCorrections`: the post-pass kar fixes.
    pub kar_corrections: Vec<KarCorrection>,
    /// `GroupKarCorrections`: the group-wide kar fixes, in file order. Their
    /// expanded pairs are already part of `post_replacements`.
    pub group_kar_corrections: Vec<GroupKarCorrection>,
    /// `RaPhalaGroups`: group name → ANSI glyph texts.
    pub ansi_groups: HashMap<String, Vec<String>>,
    /// `ConsonantGroups`: group name → Unicode cluster texts.
    pub consonant_groups: HashMap<String, Vec<String>>,
    /// Whether this table came from a file.
    ///
    /// It decides whether the layout engines apply the full-form tables: the
    /// shipped default never called `ResetAnsiToDefaults`, so its engines
    /// assemble ক্ত from its stages (and the built-in captures say `K—`), while
    /// loading a file fills those tables and the engines then collapse it to
    /// the file's single glyph.
    file_tables: bool,
}

impl Mapping {
    /// Whether a file supplied these tables (see the field).
    #[must_use]
    pub fn has_file_tables(&self) -> bool {
        self.file_tables
    }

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

    /// The rule for one kar, if the file has one.
    #[must_use]
    pub fn vowel_rule(&self, kar: char) -> Option<&VowelRule> {
        self.vowel_rules
            .iter()
            .find(|rule| rule.kar.starts_with(kar))
    }

    /// The longest entry of `group` that ends at `end` in `text` (`MatchGroupLength`
    /// over both group maps), with `0` for no match.
    #[must_use]
    pub fn group_match_len(&self, text: &[char], end: usize, group: &str) -> usize {
        let mut best = 0;
        for entries in [
            self.ansi_groups.get(group),
            self.consonant_groups.get(group),
        ]
        .into_iter()
        .flatten()
        {
            for entry in entries {
                let entry: Vec<char> = entry.chars().collect();
                if entry.is_empty() || entry.len() > end + 1 {
                    continue;
                }
                let start = end + 1 - entry.len();
                if text[start..=end] == entry[..] && !has_hasanta_before(text, start) {
                    best = best.max(entry.len());
                }
            }
        }
        best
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
    /// Reading the file is the shell's job: this crate converts text and
    /// nothing else, so it takes the text the host has already read.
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

        // A file is an **override layer**: `uAnsiEngineManager` keeps the
        // compiled registry and the file only replaces the values it names
        // (`AnsiOverrides`). An empty `Value` means "keep the built-in glyph"
        // — V3's `A_Taka` is empty and still converts ৳ to `$` — and a row may
        // name only one side (V7's `A_Dari` has a `Value` and no `UnicodeKey`).
        let mut constant_rows: Vec<Constant> = Self::builtin().constants.clone();
        let mut by_name: HashMap<String, usize> = constant_rows
            .iter()
            .enumerate()
            .map(|(index, row)| (row.name.clone(), index))
            .collect();
        for (category, group) in sections {
            let Some(group) = group.as_object() else {
                continue;
            };
            for (name, entry) in group {
                let text = |field: &str| entry.get(field).and_then(Value::as_str).unwrap_or("");
                let unicode_key = text("UnicodeKey");
                let ansi = text("Value");
                if unicode_key.is_empty() && ansi.is_empty() {
                    continue;
                }
                match by_name.get(name) {
                    Some(index) => {
                        let new_ansi = decode(ansi, &constant_rows);
                        let new_bengali = decode(unicode_key, &constant_rows);
                        let row = &mut constant_rows[*index];
                        if !ansi.is_empty() {
                            row.ansi = new_ansi;
                        }
                        if !unicode_key.is_empty() {
                            row.bengali = new_bengali;
                        }
                    }
                    None => {
                        let bengali = decode(unicode_key, &constant_rows);
                        constant_rows.push(Constant {
                            name: name.clone(),
                            category: category.clone(),
                            bengali,
                            ansi: decode(ansi, &constant_rows),
                        });
                        by_name.insert(name.clone(), constant_rows.len() - 1);
                    }
                }
            }
        }

        let mut mapping = Self {
            encoding,
            by_name,
            constants: constant_rows,
            file_tables: true,
            ..Self::default()
        };
        mapping.pre_replacements = replacements(&doc, "PreReplacements", &mapping);
        mapping.full_form_replacements = replacements(&doc, "FullFormReplacements", &mapping);
        mapping.post_replacements = replacements(&doc, "PostReplacements", &mapping);
        mapping.vowel_rules = vowel_rules(&doc, &mapping);
        mapping.rfola_rules = rfola_rules(&doc, &mapping);
        mapping.kar_corrections = kar_corrections(&doc, &mapping);
        mapping.ansi_groups = groups(&doc, "RaPhalaGroups", &mapping);
        mapping.consonant_groups = groups(&doc, "ConsonantGroups", &mapping);
        // The expansion reads `RaPhalaGroups`, so it runs after the groups are
        // parsed; Delphi does the same while it walks the document.
        mapping.expand_group_kar_corrections(&doc);
        Ok(mapping)
    }

    /// Parses `GroupKarCorrections` and appends its expanded pairs to
    /// `post_replacements`.
    ///
    /// Every `{group, from, to}` row rewrites each member of the
    /// `RaPhalaGroups` group twice: `member + from → member + to` and
    /// `from + member → to + member`, because `FinalTouch` swaps the kar and
    /// the r-phala glyph. Rows naming a group the document does not define add
    /// nothing to the pipeline (Delphi still records them, and so does this).
    fn expand_group_kar_corrections(&mut self, doc: &Value) {
        let Some(rows) = doc.get("GroupKarCorrections").and_then(Value::as_array) else {
            return;
        };
        for row in rows {
            let text = |field: &str| {
                row.get(field)
                    .and_then(Value::as_str)
                    .map(|raw| decode(raw, &self.constants))
                    .unwrap_or_default()
            };
            let correction = GroupKarCorrection {
                group: text("group"),
                from: text("from"),
                to: text("to"),
            };
            let members = self
                .ansi_groups
                .get(&correction.group)
                .cloned()
                .unwrap_or_default();
            for member in members {
                for (key, value) in [
                    (
                        format!("{member}{}", correction.from),
                        format!("{member}{}", correction.to),
                    ),
                    (
                        format!("{}{member}", correction.from),
                        format!("{}{member}", correction.to),
                    ),
                ] {
                    if !key.is_empty() && key != value {
                        self.post_replacements.push((key, value));
                    }
                }
            }
            self.group_kar_corrections.push(correction);
        }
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

/// `HasHasantaBefore`: whether the character in front of `start` is a hasanta,
/// looking past zero-width joiners.
pub(crate) fn has_hasanta_before(text: &[char], start: usize) -> bool {
    let mut index = start;
    let mut steps = 0;
    while index > 0 && matches!(text[index - 1], '\u{200c}' | '\u{200d}') && steps < 64 {
        index -= 1;
        steps += 1;
    }
    index > 0 && text[index - 1] == '\u{9cd}'
}

/// `VowelRules`: `{ "<kar>": { "default": …, "mappings": [ … ] } }`.
fn vowel_rules(doc: &Value, mapping: &Mapping) -> Vec<VowelRule> {
    let Some(rules) = doc.get("VowelRules").and_then(Value::as_object) else {
        return Vec::new();
    };
    let text = |value: &Value, field: &str| {
        value
            .get(field)
            .and_then(Value::as_str)
            .map(|raw| decode(raw, &mapping.constants))
            .unwrap_or_default()
    };
    rules
        .iter()
        .map(|(kar, rule)| VowelRule {
            kar: decode(kar, &mapping.constants),
            default: text(rule, "default"),
            toggle: text(rule, "toggle"),
            toggle_backspace: text(rule, "toggle") == "backspace",
            mappings: rule
                .get("mappings")
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .map(|row| VowelMapping {
                            consonants: text(row, "consonants"),
                            value: text(row, "value"),
                            alt: text(row, "alt"),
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
                            process: text(row, "process").to_lowercase(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect()
}

/// `RfolaRules`: an array of tail-match rules, in the file's order.
fn rfola_rules(doc: &Value, mapping: &Mapping) -> Vec<RfolaRule> {
    let Some(rows) = doc.get("RfolaRules").and_then(Value::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .map(|row| {
            let text = |field: &str| {
                row.get(field)
                    .and_then(Value::as_str)
                    .map(|raw| decode(raw, &mapping.constants))
                    .unwrap_or_default()
            };
            RfolaRule {
                consonants: text("consonants"),
                value: text("value"),
                half_value: text("halfValue"),
                replace_len: row
                    .get("replaceLen")
                    .and_then(Value::as_u64)
                    .map_or(2, |len| len as usize),
                context_group: text("contextGroup"),
                context_value: text("contextValue"),
                context_replace_len: row
                    .get("contextReplaceLen")
                    .and_then(Value::as_u64)
                    .map_or(0, |len| len as usize),
            }
        })
        .collect()
}

/// `KarCorrections`: `{ "char": …, "from": …, "to": … }` rows.
fn kar_corrections(doc: &Value, mapping: &Mapping) -> Vec<KarCorrection> {
    let Some(rows) = doc.get("KarCorrections").and_then(Value::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .map(|row| {
            let text = |field: &str| {
                row.get(field)
                    .and_then(Value::as_str)
                    .map(|raw| decode(raw, &mapping.constants))
                    .unwrap_or_default()
            };
            KarCorrection {
                char_str: text("char"),
                from: text("from"),
                to: text("to"),
            }
        })
        .collect()
}

/// `RaPhalaGroups` / `ConsonantGroups`: `{ "<group>": [ "<entry>", … ] }`.
fn groups(doc: &Value, section: &str, mapping: &Mapping) -> HashMap<String, Vec<String>> {
    let Some(groups) = doc.get(section).and_then(Value::as_object) else {
        return HashMap::new();
    };
    groups
        .iter()
        .map(|(name, entries)| {
            let entries = entries
                .as_array()
                .map(|rows| {
                    rows.iter()
                        .filter_map(Value::as_str)
                        .map(|raw| decode(raw, &mapping.constants))
                        .collect()
                })
                .unwrap_or_default();
            (name.clone(), entries)
        })
        .collect()
}
