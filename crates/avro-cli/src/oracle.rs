//! Import a Delphi oracle capture into corpus lines (plan R-D5).
//!
//! The harness (`oracle/src/AvroOracle.dpr`) writes two UTF-8 TSV files rather
//! than JSON: Delphi has no JSON writer worth the trouble, and escaping Bengali
//! text by hand in Pascal is a way to lose bytes quietly. This module is the
//! other half — it reads the capture, replays the edit stream to compute
//! `final`, and writes corpus lines labelled `"source": "delphi"`.
//!
//! The split matters: the *capture* is the oracle, this module only transcribes
//! it. Nothing here may invent an edit; a capture that does not replay cleanly
//! is an error, not something to repair.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use avro_core::layout::keymap::{Suffix, legacy_name};

/// What an import produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    /// Corpus lines written.
    pub cases: usize,
    /// The file they went to.
    pub path: PathBuf,
}

/// Reads a capture and writes a corpus file in `mode` (`unicode` or `ansi`).
pub fn import_with_mode(
    keys_path: &Path,
    edits_path: &Path,
    layout: &str,
    style: &str,
    mode: &str,
    out_path: &Path,
) -> Result<Imported, String> {
    let keys = fs::read_to_string(keys_path)
        .map_err(|error| format!("{}: {error}", keys_path.display()))?;
    let edits = fs::read_to_string(edits_path)
        .map_err(|error| format!("{}: {error}", edits_path.display()))?;

    let body = render_with_mode(&keys, &edits, layout, style, mode)?;
    fs::write(out_path, &body).map_err(|error| format!("{}: {error}", out_path.display()))?;
    Ok(Imported {
        cases: body.lines().count(),
        path: out_path.to_path_buf(),
    })
}

/// The corpus lines for a capture, as text.
///
/// Separate from [`import_with_mode`] so the transcription can be tested
/// without a temporary file.
#[cfg(test)]
pub fn render(
    keys_tsv: &str,
    edits_tsv: &str,
    layout: &str,
    style: &str,
) -> Result<String, String> {
    render_with_mode(keys_tsv, edits_tsv, layout, style, "unicode")
}

/// The corpus lines for a capture in `mode` (`unicode` or `ansi`), as text.
pub fn render_with_mode(
    keys_tsv: &str,
    edits_tsv: &str,
    layout: &str,
    style: &str,
    mode: &str,
) -> Result<String, String> {
    if mode != "unicode" && mode != "ansi" {
        return Err(format!(
            "unknown mode `{mode}`: expected `unicode` or `ansi`"
        ));
    }
    if style != "modern" && style != "old" {
        return Err(format!(
            "unknown style `{style}`: expected `modern` or `old`"
        ));
    }
    if layout.is_empty() {
        return Err("the layout id must not be empty".to_owned());
    }

    // Delphi's TStringList.SaveToFile writes a UTF-8 BOM; it is not part of
    // the first case id.
    let keys = parse_keys(keys_tsv.strip_prefix('\u{feff}').unwrap_or(keys_tsv))?;
    let captures = parse_edits(edits_tsv.strip_prefix('\u{feff}').unwrap_or(edits_tsv))?;

    let mut out = String::new();
    for (id, fields) in &captures {
        let Some(virtual_keys) = keys.get(id) else {
            return Err(format!("`{id}` has edits but no keys"));
        };
        if fields.len() != virtual_keys.len() {
            return Err(format!(
                "`{id}`: {} keys were pressed but {} edits came back",
                virtual_keys.len(),
                fields.len(),
            ));
        }
        if virtual_keys.iter().any(|press| press.vk == 0xFF) {
            return Err(format!("`{id}` mentions a reserved probe key (0xFF)"));
        }

        let names = virtual_keys
            .iter()
            .map(key_name)
            .collect::<Result<Vec<_>, _>>()?;

        let mut document = String::new();
        let mut edits = Vec::with_capacity(fields.len());
        for (index, field) in fields.iter().enumerate() {
            let (erase, text) =
                parse_field(field).map_err(|error| format!("`{id}` key {index}: {error}"))?;
            apply(&mut document, erase, &text)
                .map_err(|error| format!("`{id}` key {index}: {error}"))?;
            edits.push(serde_json::json!({ "erase": erase, "text": text }));
        }

        let case = serde_json::json!({
            "id": id,
            "layout": layout,
            "style": style,
            "mode": mode,
            "keys": names,
            "expected": { "edits": edits, "final": document },
            "source": "delphi",
        });
        writeln!(out, "{case}").map_err(|error| format!("writing the case: {error}"))?;
    }

    Ok(out)
}

/// One key press of a capture: a virtual key plus the modifiers held for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Press {
    vk: u32,
    shift: bool,
    alt_gr: bool,
}

/// `id<TAB>press,press,press` per line; a press is `vk` with an optional `s`
/// (Shift held) and `a` (AltGr held) suffix, in that order (`83s`, `69a`).
fn parse_keys(tsv: &str) -> Result<BTreeMap<String, Vec<Press>>, String> {
    let mut keys = BTreeMap::new();
    for (number, line) in tsv.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let (id, list) = line
            .split_once('\t')
            .ok_or_else(|| format!("keys line {} has no tab: {line:?}", number + 1))?;
        let virtual_keys = list
            .split(',')
            .map(|token| parse_press(token.trim(), number + 1))
            .collect::<Result<Vec<_>, _>>()?;
        keys.insert(id.to_owned(), virtual_keys);
    }
    Ok(keys)
}

/// `vk` followed by the modifier suffixes the harness wrote for that press.
fn parse_press(token: &str, line: usize) -> Result<Press, String> {
    let (digits, alt_gr) = match token.strip_suffix('a') {
        Some(rest) => (rest, true),
        None => (token, false),
    };
    let (digits, shift) = match digits.strip_suffix('s') {
        Some(rest) => (rest, true),
        None => (digits, false),
    };
    let vk = digits
        .parse::<u32>()
        .map_err(|error| format!("keys line {line}: `{token}`: {error}"))?;
    Ok(Press { vk, shift, alt_gr })
}

/// `id<TAB>field<TAB>field…` per line; a field is `erase|text` or empty.
fn parse_edits(tsv: &str) -> Result<Vec<(String, Vec<String>)>, String> {
    let mut captures = Vec::new();
    for (number, line) in tsv.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut parts = line.split('\t');
        let id = parts
            .next()
            .ok_or_else(|| format!("edits line {} is empty", number + 1))?;
        captures.push((id.to_owned(), parts.map(str::to_owned).collect()));
    }
    Ok(captures)
}

/// `erase|text`, or an empty field for a key that produced no edit.
fn parse_field(field: &str) -> Result<(u32, String), String> {
    if field.is_empty() {
        return Ok((0, String::new()));
    }
    let (erase, text) = field
        .split_once('|')
        .ok_or_else(|| format!("edit field without a `|`: {field:?}"))?;
    let erase = erase
        .parse::<u32>()
        .map_err(|error| format!("erase count {erase:?}: {error}"))?;
    Ok((erase, text.to_owned()))
}

/// Applies one edit the way a shell does, enforcing the UTF-16 rule.
fn apply(document: &mut String, erase: u32, text: &str) -> Result<(), String> {
    let mut left = erase as usize;
    while left > 0 {
        let ch = document
            .chars()
            .next_back()
            .ok_or_else(|| "erase goes past the start of the document".to_owned())?;
        if ch.len_utf16() > left {
            return Err("erase splits a surrogate pair".to_owned());
        }
        left -= ch.len_utf16();
        document.pop();
    }
    document.push_str(text);
    Ok(())
}

/// The logical key name the corpus uses for a key press.
///
/// The base name is the one the corpus already speaks (`j`, `oem3`); the
/// modifiers the harness held are spelled as prefixes, because the corpus
/// runner replays them as [`avro_core::key::Modifiers`] rather than as
/// different virtual keys.
fn key_name(press: &Press) -> Result<String, String> {
    let base = match press.vk {
        // Virtual key 1 has no layout name. Block 11 uses it as the "no glyph"
        // control (same role as F1), so the corpus spells it for what it is.
        0x01 => "unmapped".to_owned(),
        0x08 => "backspace".to_owned(),
        0x1B => "escape".to_owned(),
        0x20 => "space".to_owned(),
        // A key the layout has no glyph for. It is captured as a control next
        // to Escape, to show that releasing a buffered kar is not Escape's
        // own behaviour.
        0x70 => "f1".to_owned(),
        vk => {
            let legacy = legacy_name(vk, Suffix::Normal)
                .ok_or_else(|| format!("no layout key for virtual key {vk}"))?;
            let base = legacy.strip_prefix("Key_").unwrap_or(&legacy);
            let base = base.strip_suffix("_Normal").unwrap_or(base);
            base.to_ascii_lowercase()
        }
    };
    let mut name = String::new();
    if press.shift {
        name.push_str("shift+");
    }
    if press.alt_gr {
        name.push_str("altgr+");
    }
    name.push_str(&base);
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEYS: &str = "c900001\t74,86,71\nc900002\t68,74\n";

    #[test]
    fn a_capture_becomes_corpus_lines() {
        let edits = "c900001\t0|কলম\t\t\nc900002\t0|কি\t\n";
        let body = render(KEYS, edits, "avro-jatiyo", "modern").expect("the capture is valid");
        let lines: Vec<&str> = body.lines().collect();
        assert_eq!(lines.len(), 2);

        let case: serde_json::Value = serde_json::from_str(lines[0]).expect("valid JSON");
        assert_eq!(case["id"], "c900001");
        assert_eq!(case["layout"], "avro-jatiyo");
        assert_eq!(case["style"], "modern");
        assert_eq!(case["mode"], "unicode");
        assert_eq!(case["source"], "delphi");
        assert_eq!(case["keys"], serde_json::json!(["j", "v", "g"]));
        assert_eq!(case["expected"]["final"], "কলম");
        assert_eq!(
            case["expected"]["edits"],
            serde_json::json!([
                {"erase": 0, "text": "কলম"},
                {"erase": 0, "text": ""},
                {"erase": 0, "text": ""},
            ]),
        );
    }

    #[test]
    fn an_edit_that_erases_is_replayed_before_the_next_one() {
        let keys = "c1\t68,74\n";
        // া first, then ক: the second edit rewrites what the first typed.
        let edits = "c1\t0|কি\t1|ো\n";
        let body = render(keys, edits, "avro-jatiyo", "old").expect("valid");
        let case: serde_json::Value =
            serde_json::from_str(body.lines().next().expect("a line")).expect("valid JSON");
        assert_eq!(case["expected"]["final"], "কো");
    }

    #[test]
    fn a_capture_that_does_not_replay_is_an_error() {
        let keys = "c1\t68\n";
        let edits = "c1\t2|ক\n";
        let error = render(keys, edits, "avro-jatiyo", "old").expect_err("erase past the start");
        assert!(error.contains("past the start"), "{error}");
    }

    #[test]
    fn a_capture_with_the_wrong_number_of_edits_is_an_error() {
        let keys = "c1\t68,74\n";
        let edits = "c1\t0|কি\n";
        let error = render(keys, edits, "avro-jatiyo", "old").expect_err("count mismatch");
        assert!(error.contains("2 keys were pressed but 1 edits"), "{error}");
    }

    #[test]
    fn a_capture_without_keys_is_an_error() {
        let error = render("", "c1\t0|ক\n", "avro-jatiyo", "old").expect_err("no keys");
        assert!(error.contains("no keys"), "{error}");
    }

    fn press(vk: u32) -> Press {
        Press {
            vk,
            shift: false,
            alt_gr: false,
        }
    }

    #[test]
    fn special_keys_get_their_own_names() {
        assert_eq!(key_name(&press(0x08)).expect("backspace"), "backspace");
        assert_eq!(key_name(&press(0x20)).expect("space"), "space");
        assert_eq!(key_name(&press(0x4A)).expect("J"), "j");
        assert_eq!(key_name(&press(0x60)).expect("numpad 0"), "num0");
        assert_eq!(key_name(&press(0x01)).expect("unmapped"), "unmapped");
    }

    #[test]
    fn an_ansi_capture_is_labelled_ansi() {
        let body = render_with_mode(
            KEYS,
            "c900001\t0|K\t\t\nc900002\t0|wK\t\n",
            "avro-jatiyo",
            "modern",
            "ansi",
        )
        .expect("the capture is valid");
        let case: serde_json::Value =
            serde_json::from_str(body.lines().next().expect("a line")).expect("valid JSON");
        assert_eq!(case["mode"], "ansi");
        assert_eq!(case["expected"]["final"], "K");
    }

    #[test]
    fn an_unknown_mode_is_refused() {
        let error = render_with_mode(KEYS, "c1\t0|x\n", "avro-jatiyo", "modern", "bijoy")
            .expect_err("mode");
        assert!(error.contains("unknown mode"), "{error}");
    }

    #[test]
    fn a_held_modifier_becomes_a_name_prefix() {
        let keys = "c1\t83s,69a,68sa\n";
        let edits = "c1\t0|ূ\t0|ৄ\t0|ী\n";
        let body = render(keys, edits, "avro-jatiyo", "modern").expect("the capture is valid");
        let case: serde_json::Value =
            serde_json::from_str(body.lines().next().expect("a line")).expect("valid JSON");
        assert_eq!(
            case["keys"],
            serde_json::json!(["shift+s", "altgr+e", "shift+altgr+d"]),
        );
    }

    #[test]
    fn a_malformed_press_is_an_error() {
        let error = render("c1\t83x\n", "c1\t0|ূ\n", "avro-jatiyo", "modern")
            .expect_err("an unknown modifier suffix");
        assert!(error.contains("83x"), "{error}");
    }

    #[test]
    fn a_utf8_bom_on_the_capture_is_not_part_of_the_first_id() {
        let keys = "\u{feff}c1\t74\n";
        let edits = "\u{feff}c1\t0|ক\n";
        let body = render(keys, edits, "avro-jatiyo", "modern").expect("the BOM is ignored");
        let case: serde_json::Value =
            serde_json::from_str(body.lines().next().expect("a line")).expect("valid JSON");
        assert_eq!(case["id"], "c1");
    }

    #[test]
    fn an_unknown_style_is_refused() {
        let error = render(KEYS, "c1\t0|x\n", "avro-jatiyo", "phonetic").expect_err("style");
        assert!(error.contains("unknown style"), "{error}");
    }
}
