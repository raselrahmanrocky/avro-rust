//! The subset of TOML a `skin.toml` is written in (`docs/SKIN_FORMAT.md` §8.1).
//!
//! `pack` reads exactly the shape the format documents and nothing else: a flat
//! list of `key = value` lines, `[section]` headers, inline tables
//! (`bar = { width = 285, height = 30 }`) and quoted string keys for the mode's
//! glyph map. It is deliberately a subset with a **named error** for everything
//! outside it, because a design file that silently loses a `[buttons.tools]` is a
//! skin that silently loses a button.
//!
//! Writing a reader rather than taking a TOML crate is the phase's own rule: the
//! format's vocabulary is six scalar types, and a general parser would be a new
//! dependency for a file this project controls.

use std::collections::HashMap;

/// One value a `skin.toml` may hold.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Value {
    /// A quoted string, with its escapes resolved.
    Str(String),
    /// A non-negative integer.
    Int(i64),
    /// An inline table, `{ k = v, … }`.
    Table(Vec<(String, Value)>),
}

impl Value {
    /// The string, or an error naming the key.
    pub(super) fn string(&self, key: &str) -> Result<String, String> {
        match self {
            Self::Str(text) => Ok(text.clone()),
            other => Err(format!("`{key}` must be a quoted string, not {other:?}")),
        }
    }

    /// The integer, or an error naming the key.
    pub(super) fn integer(&self, key: &str) -> Result<i64, String> {
        match self {
            Self::Int(number) => Ok(*number),
            other => Err(format!("`{key}` must be a whole number, not {other:?}")),
        }
    }

    /// The inline table's entries.
    pub(super) fn table(&self, key: &str) -> Result<&[(String, Value)], String> {
        match self {
            Self::Table(entries) => Ok(entries),
            other => Err(format!("`{key}` must be an inline table, not {other:?}")),
        }
    }
}

/// A parsed design file: section path → key → value.
#[derive(Debug, Default)]
pub(super) struct Document {
    /// `section/key` for a plain entry, and `section` for a section header.
    entries: HashMap<String, Value>,
    /// Section headers in the order they appeared, for a deterministic report.
    sections: Vec<String>,
}

impl Document {
    /// A value at `section.key`.
    pub(super) fn get(&self, section: &str, key: &str) -> Option<&Value> {
        self.entries.get(&path(section, key))
    }

    /// A string at `section.key`.
    pub(super) fn string(&self, section: &str, key: &str) -> Result<Option<String>, String> {
        match self.get(section, key) {
            None => Ok(None),
            Some(value) => value.string(&format!("{section}.{key}")).map(Some),
        }
    }

    /// A string the file must have.
    pub(super) fn required_string(&self, section: &str, key: &str) -> Result<String, String> {
        self.string(section, key)?
            .ok_or_else(|| format!("`skin.toml` is missing `{section}.{key}`"))
    }

    /// An integer at `section.key`.
    pub(super) fn integer(&self, section: &str, key: &str) -> Result<Option<i64>, String> {
        match self.get(section, key) {
            None => Ok(None),
            Some(value) => value.integer(&format!("{section}.{key}")).map(Some),
        }
    }

    /// An integer the file must have, narrowed to `u32`.
    pub(super) fn required_u32(&self, section: &str, key: &str) -> Result<u32, String> {
        let value = self
            .integer(section, key)?
            .ok_or_else(|| format!("`skin.toml` is missing `{section}.{key}`"))?;
        u32::try_from(value)
            .map_err(|_| format!("`{section}.{key}` is {value}, which is not a size"))
    }

    /// The keys of a section, in the order the file wrote them.
    pub(super) fn keys(&self, section: &str) -> Vec<(String, &Value)> {
        let prefix = format!("{section}/");
        let mut keys: Vec<(String, &Value)> = self
            .entries
            .iter()
            .filter_map(|(path, value)| {
                path.strip_prefix(&prefix)
                    .filter(|rest| !rest.contains('/'))
                    .map(|rest| (String::from(rest), value))
            })
            .collect();
        keys.sort_by(|a, b| a.0.cmp(&b.0));
        keys
    }
}

/// Parses a `skin.toml`.
///
/// # Errors
///
/// A message naming the line and the reason: an unterminated string or table, a
/// value that is not one of the three supported shapes, a duplicate key, or a
/// line that is not `key = value`.
pub(super) fn parse(text: &str) -> Result<Document, String> {
    let mut document = Document::default();
    let mut section = String::new();
    for (number, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let number = number + 1;
        if line.starts_with('[') {
            let Some(inner) = line
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
            else {
                return Err(format!("line {number}: an unterminated `[section]`"));
            };
            section = inner.trim().to_owned();
            if document.sections.contains(&section) {
                return Err(format!("line {number}: `[{section}]` appears twice"));
            }
            document.sections.push(section.clone());
            continue;
        }
        let Some((key, value)) = split_equals(line) else {
            return Err(format!("line {number}: expected `key = value`"));
        };
        let key = unquote(key.trim())
            .ok_or_else(|| format!("line {number}: an unterminated quoted key"))?;
        let value = parse_value(value.trim(), number)?;
        let path = if section.is_empty() {
            key
        } else {
            format!("{section}/{key}")
        };
        if document.entries.insert(path.clone(), value).is_some() {
            return Err(format!("line {number}: `{path}` appears twice"));
        }
    }
    Ok(document)
}

/// The map key a `section.key` pair is stored under.
///
/// A top-level key has no prefix: `[section]` headers are rare in a design file
/// and a leading `/` would make `name` and `/name` two different entries.
fn path(section: &str, key: &str) -> String {
    if section.is_empty() {
        key.to_owned()
    } else {
        format!("{section}/{key}")
    }
}

/// Drops a `#` comment, respecting quotes.
fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    for (at, character) in line.char_indices() {
        match character {
            '"' => in_string = !in_string,
            '#' if !in_string => return &line[..at],
            _ => {}
        }
    }
    line
}

/// Splits on the first `=` that is not inside a quoted key.
fn split_equals(line: &str) -> Option<(&str, &str)> {
    let mut in_string = false;
    for (at, character) in line.char_indices() {
        match character {
            '"' => in_string = !in_string,
            '=' if !in_string => return Some((&line[..at], &line[at + 1..])),
            _ => {}
        }
    }
    None
}

/// A quoted string without its quotes, or an unquoted one as-is.
fn unquote(text: &str) -> Option<String> {
    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') {
        let inner = &text[1..text.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(character) = chars.next() {
            if character == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other @ ('"' | '\\')) => out.push(other),
                    _ => return None,
                }
            } else {
                out.push(character);
            }
        }
        Some(out)
    } else if text.starts_with('"') || text.ends_with('"') {
        None
    } else {
        Some(text.to_owned())
    }
}

/// One value: a string, an integer or an inline table.
fn parse_value(text: &str, number: usize) -> Result<Value, String> {
    if let Some(rest) = text.strip_prefix('{') {
        let Some(inner) = rest.strip_suffix('}') else {
            return Err(format!("line {number}: an unterminated `{{ … }}` table"));
        };
        let mut entries = Vec::new();
        for part in split_top_level(inner) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let Some((key, value)) = split_equals(part) else {
                return Err(format!("line {number}: `{part}` is not `key = value`"));
            };
            let key = unquote(key.trim())
                .ok_or_else(|| format!("line {number}: an unterminated quoted key"))?;
            if entries
                .iter()
                .any(|(seen, _): &(String, Value)| *seen == key)
            {
                return Err(format!("line {number}: `{key}` appears twice in one table"));
            }
            entries.push((key, parse_value(value.trim(), number)?));
        }
        return Ok(Value::Table(entries));
    }
    if text.starts_with('"') {
        return unquote(text)
            .map(Value::Str)
            .ok_or_else(|| format!("line {number}: an unterminated string"));
    }
    text.parse::<i64>()
        .map(Value::Int)
        .map_err(|_| format!("line {number}: `{text}` is not a string, a number or a table"))
}

/// Splits a table's body on commas that are not inside quotes or nested tables.
fn split_top_level(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth = 0_usize;
    let mut in_string = false;
    for (at, character) in text.char_indices() {
        match character {
            '"' => in_string = !in_string,
            '{' if !in_string => depth += 1,
            '}' if !in_string => depth = depth.saturating_sub(1),
            ',' if !in_string && depth == 0 => {
                parts.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESIGN: &str = r##"
# a design file
name = "Default"
designer = "OmicronLab"
comment = "Based on the WMP 11 interface"
bar = { width = 285, height = 30 }

[buttons.avro-icon]
x = 3
y = 0
w = 30
h = 30
normal = "logo.svg"
over = "logo-over.svg"

[buttons.keyboard-mode]
x = 35
y = 0
w = 55
h = 22
normal = "mode-plate.svg"
label = { align = "center", valign = "middle", family = "Nirmala UI", size = 11, weight = 700, color = "#f4f8ff" }

[buttons.keyboard-mode.glyphs]
"English" = "mode-english.svg"
"বাংলা" = "mode-bangla.svg"
"##;

    #[test]
    fn the_documented_shape_parses() {
        let document = parse(DESIGN).expect("the design file parses");
        assert_eq!(
            document.string("", "name").unwrap().as_deref(),
            Some("Default")
        );
        assert_eq!(document.integer("", "w").unwrap(), None);
        let bar = document
            .get("", "bar")
            .expect("bar")
            .table("bar")
            .expect("a table");
        assert_eq!(bar.len(), 2);
        assert_eq!(
            document
                .string("buttons.avro-icon", "normal")
                .unwrap()
                .as_deref(),
            Some("logo.svg"),
        );
        assert_eq!(
            document.required_u32("buttons.keyboard-mode", "w").unwrap(),
            55
        );
        let glyphs = document.keys("buttons.keyboard-mode.glyphs");
        assert_eq!(glyphs.len(), 2);
        assert_eq!(glyphs[0].0, "English");
    }

    #[test]
    fn a_comment_inside_a_string_is_not_a_comment() {
        let document = parse("comment = \"a # b\"\n").expect("parses");
        assert_eq!(
            document.string("", "comment").unwrap().as_deref(),
            Some("a # b"),
        );
    }

    #[test]
    fn the_errors_name_the_line() {
        assert!(parse("oops\n").unwrap_err().contains("line 1"));
        assert!(
            parse("a = \"unterminated\n")
                .unwrap_err()
                .contains("line 1")
        );
        assert!(
            parse("a = 1\na = 2\n")
                .unwrap_err()
                .contains("appears twice")
        );
        assert!(parse("[s]\n[s]\n").unwrap_err().contains("appears twice"));
    }
}
