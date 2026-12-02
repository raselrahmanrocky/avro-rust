//! Corpus loading, validation and the differential runner (plan §11.2).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use avro_core::layout::keymap::{self, Suffix};
use avro_core::layout::{Layout, avrolayout};
use avro_core::{
    AnsiMapping, Edit, Engine, KeyEvent, LayoutId, ModernEngine, Modifiers, OldEngine, OutputMode,
    Phase, PhoneticEngine, TypingStyle, dispatch,
};
use serde::Deserialize;

/// Virtual key of Backspace, as the shells will normalise it.
const BACKSPACE_VK: u32 = 0x08;

/// Virtual key of Space. The engines distinguish it from a text event.
const SPACE_VK: u32 = 0x20;

/// Virtual key of Escape: a caret-moving key, which only drops the ledger.
///
/// It does *not* release a buffered kar on its own — that is any press with no
/// layout glyph, and Escape is simply the one such key the Jatiya layout
/// reaches (`f1` below is the control that shows it, corpus c001602/c001609).
const ESCAPE_VK: u32 = 0x1B;

/// Virtual key of F1, a key the layout has no glyph for. The corpus uses it as
/// the control that shows the release is any unmapped key's, not Escape's.
const F1_VK: u32 = 0x70;

/// Where the shipped `.avrolayout` fixtures live, relative to the repo root.
const FIXTURES: &str = "tests/fixtures";

/// Corpus layout ids whose fixture file is not named after the id.
///
/// `avro-jatiyo` is the id the oracle importer and the corpus use; the file is
/// the shipped layout, named after the layout itself.
const LAYOUT_FILES: &[(&str, &str)] = &[("avro-jatiyo", "national-jatiya.avrolayout")];

/// One corpus case: a key script and the edit stream it must produce.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    /// Stable identifier, unique across the corpus.
    pub id: String,
    /// Layout id the keys are typed on.
    pub layout: String,
    /// `modern` or `old`.
    pub style: String,
    /// `unicode` or `ansi`.
    pub mode: String,
    /// Logical key names, not scancodes.
    pub keys: Vec<String>,
    /// What the engine must produce.
    pub expected: Expected,
    /// Provenance: `hand` or `delphi`. Absent means `hand`.
    #[serde(default)]
    pub source: Option<String>,
}

/// The expected result of a case.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expected {
    /// The edit stream, in order.
    pub edits: Vec<ExpectedEdit>,
    /// The document's text after every edit has been applied.
    #[serde(rename = "final")]
    pub final_text: String,
}

/// One expected edit.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectedEdit {
    /// UTF-16 code units erased before the caret.
    pub erase: u32,
    /// Replacement text, logical order.
    pub text: String,
}

/// A loaded corpus: the files it came from and its cases, in file order.
#[derive(Debug, Default)]
pub struct Corpus {
    files: Vec<PathBuf>,
    cases: Vec<Case>,
}

impl Corpus {
    /// The files that were read.
    #[must_use]
    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    /// The cases, in file and line order.
    #[must_use]
    pub fn cases(&self) -> &[Case] {
        &self.cases
    }

    /// How the cases are labelled by provenance.
    #[must_use]
    pub fn counts(&self) -> Counts {
        let mut counts = Counts {
            cases: self.cases.len(),
            ..Counts::default()
        };
        for case in &self.cases {
            match case.source.as_deref() {
                Some("hand") => counts.hand += 1,
                Some("delphi") => counts.delphi += 1,
                _ => counts.unlabelled += 1,
            }
        }
        counts
    }
}

/// Cases per provenance label.
#[derive(Debug, Default, Clone, Copy)]
pub struct Counts {
    /// All cases.
    pub cases: usize,
    /// Cases written by hand from the plan.
    pub hand: usize,
    /// Cases emitted by the Delphi oracle harness.
    pub delphi: usize,
    /// Cases with no `source` field.
    pub unlabelled: usize,
}

/// Reads every path, which may be a corpus file or a directory of `*.jsonl`.
pub fn load_many(paths: &[String]) -> Result<Corpus, String> {
    let mut corpus = Corpus::default();
    for path in paths {
        let path = Path::new(path);
        let files = discover(path)?;
        for file in files {
            read_file(&file, &mut corpus.cases)?;
            corpus.files.push(file);
        }
    }
    Ok(corpus)
}

/// Resolves one argument to the corpus files it names.
fn discover(path: &Path) -> Result<Vec<PathBuf>, String> {
    if path.is_dir() {
        let mut files: Vec<PathBuf> = fs::read_dir(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|candidate| candidate.extension().and_then(|ext| ext.to_str()) == Some("jsonl"))
            .collect();
        files.sort();
        if files.is_empty() {
            return Err(format!("no *.jsonl files under {}", path.display()));
        }
        Ok(files)
    } else if path.is_file() {
        Ok(vec![path.to_path_buf()])
    } else {
        Err(format!("no such corpus path: {}", path.display()))
    }
}

/// Parses one corpus file, skipping blank lines and `#` comments.
fn read_file(file: &Path, cases: &mut Vec<Case>) -> Result<(), String> {
    let text = fs::read_to_string(file)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let case: Case = serde_json::from_str(line)
            .map_err(|error| format!("{}:{}: invalid case: {error}", file.display(), index + 1))?;
        cases.push(case);
    }
    Ok(())
}

/// Every structural problem in the corpus; empty when it is valid.
#[must_use]
pub fn validate(corpus: &Corpus) -> Vec<String> {
    let mut problems = Vec::new();
    let mut ids = BTreeSet::new();

    for case in corpus.cases() {
        if case.id.is_empty() {
            problems.push("a case has an empty id".to_owned());
        } else if !ids.insert(case.id.as_str()) {
            problems.push(format!("{}: duplicate case id", case.id));
        }
        if case.layout.is_empty() {
            problems.push(format!("{}: empty layout", case.id));
        }
        if let Err(error) = TypingStyle::parse(&case.style) {
            problems.push(format!("{}: {error}", case.id));
        }
        if OutputMode::parse(&case.mode).is_none() {
            problems.push(format!(
                "{}: unknown mode `{}` (expected `unicode` or `ansi`)",
                case.id, case.mode
            ));
        }
        if case.keys.is_empty() {
            problems.push(format!("{}: no keys", case.id));
        }
        match case.source.as_deref() {
            None | Some("hand" | "delphi") => {}
            Some(other) => problems.push(format!(
                "{}: unknown source `{other}` (expected `hand` or `delphi`)",
                case.id
            )),
        }
        // An empty edit is meaningful: the engine consumed the key (a buffered
        // kar, a backspace that only cancels one) or passed it to the host.
        // There is exactly one edit per key, so leaving it out would misalign
        // the stream; `{erase:0, text:""}` is how it is written down.
    }

    problems
}

/// One mismatch between the Rust engine and a corpus case.
#[derive(Debug)]
pub struct Mismatch {
    /// The case id.
    pub id: String,
    /// What differed, in one line.
    pub detail: String,
}

/// The result of a differential run.
#[derive(Debug, Default)]
pub struct RunReport {
    /// Cases attempted.
    pub total: usize,
    /// Cases whose edit stream and final text matched.
    pub matched: usize,
    /// Cases that did not.
    pub mismatches: Vec<Mismatch>,
}

/// Replays every case through the Rust engine.
///
/// The fixture directory defaults to `tests/fixtures` under the current
/// directory, then to the one next to this crate — enough for `cargo run` from
/// the repo root and for `cargo test`.
#[must_use]
pub fn run(corpus: &Corpus) -> RunReport {
    run_with(corpus, &default_fixtures())
}

/// Replays every case through the Rust engine, reading layouts from `fixtures`.
#[must_use]
pub fn run_with(corpus: &Corpus, fixtures: &Path) -> RunReport {
    run_with_mapping(corpus, fixtures, None)
}

/// Replays every case with `mapping` selected instead of the built-in table
/// (`--ansi-mapping`), which is how a version is verified by typing.
#[must_use]
pub fn run_with_ansi_mapping(corpus: &Corpus, mapping: &AnsiMapping) -> RunReport {
    run_with_mapping(corpus, &default_fixtures(), Some(mapping))
}

/// Replays every case with `mapping` selected instead of the built-in table.
#[must_use]
pub fn run_with_mapping(
    corpus: &Corpus,
    fixtures: &Path,
    mapping: Option<&AnsiMapping>,
) -> RunReport {
    let mut report = RunReport::default();
    for case in corpus.cases() {
        report.total += 1;
        match run_case(case, fixtures, mapping) {
            None => report.matched += 1,
            Some(detail) => report.mismatches.push(Mismatch {
                id: case.id.clone(),
                detail,
            }),
        }
    }
    report
}

/// Runs one case; `None` means it matched.
fn run_case(case: &Case, fixtures: &Path, mapping: Option<&AnsiMapping>) -> Option<String> {
    let Some(mode) = OutputMode::parse(&case.mode) else {
        return Some(format!("unknown mode `{}`", case.mode));
    };
    let Ok(style) = TypingStyle::parse(&case.style) else {
        return Some(format!("unknown style `{}`", case.style));
    };

    // The corpus style is the setting the Delphi dispatcher reads, so route
    // through the same rule rather than picking an engine by hand.
    let layout_id = LayoutId::new(case.layout.as_str());
    let mut engine: Box<dyn Engine> = match dispatch::route(&layout_id, style == TypingStyle::Old) {
        // The grammar has no table to load: a phonetic case names no fixture and
        // declares no style (`docs/PARITY.md`, R-D16).
        dispatch::EngineRoute::Phonetic => Box::new(PhoneticEngine::new(Layout::new(
            layout_id.clone(),
            case.layout.as_str(),
        ))),
        dispatch::EngineRoute::Fixed { style: routed } if routed != style => {
            return Some(format!(
                "style `{}` does not match the routed style `{}`",
                case.style,
                routed.as_str(),
            ));
        }
        dispatch::EngineRoute::Fixed { .. } => {
            let layout = match load_fixture(fixtures, &case.layout) {
                Ok(layout) => layout,
                Err(error) => return Some(error),
            };
            if !layout.styles.contains(&style) {
                return Some(format!(
                    "layout `{}` does not declare the `{}` style",
                    case.layout,
                    style.as_str(),
                ));
            }
            match style {
                TypingStyle::Modern => Box::new(ModernEngine::new(layout)),
                TypingStyle::Old => Box::new(OldEngine::new(layout)),
            }
        }
    };
    engine.set_mode(mode);
    if let Some(mapping) = mapping {
        engine.set_ansi_mapping(mapping.clone());
    }

    // One edit per key. A swallowed key (a buffered kar, a backspace that only
    // cancels one) has no text and is written `{erase:0, text:""}`, exactly like
    // a key the engine passes to the host; `swallow` is a shell concern and is
    // not part of the corpus contract (tests/corpus/SCHEMA.md).
    let mut edits = Vec::with_capacity(case.keys.len());
    for key in &case.keys {
        let event = match key_event(key) {
            Ok(event) => event,
            Err(error) => return Some(error),
        };
        edits.push(engine.key(event));
    }

    let document = match replay(&edits) {
        Ok(document) => document,
        Err(error) => return Some(error),
    };
    if document != case.expected.final_text {
        return Some(format!(
            "expected final {:?}, got {:?}",
            case.expected.final_text, document
        ));
    }
    if edits.len() != case.expected.edits.len() {
        return Some(format!(
            "expected {} edits, got {}",
            case.expected.edits.len(),
            edits.len()
        ));
    }
    for (index, (actual, expected)) in edits.iter().zip(&case.expected.edits).enumerate() {
        if actual.erase != expected.erase || actual.insert != expected.text {
            return Some(format!(
                "edit {index}: expected erase {} + {:?}, got erase {} + {:?}",
                expected.erase, expected.text, actual.erase, actual.insert
            ));
        }
    }
    None
}

/// The fixture directory used when the caller does not name one.
fn default_fixtures() -> PathBuf {
    let from_cwd = PathBuf::from(FIXTURES);
    if from_cwd.is_dir() {
        from_cwd
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
    }
}

/// Finds and parses the `.avrolayout` fixture for a corpus layout id.
fn load_fixture(fixtures: &Path, layout: &str) -> Result<Layout, String> {
    let mut candidates = vec![format!("{layout}.avrolayout")];
    for (id, file) in LAYOUT_FILES {
        if *id == layout {
            candidates.push((*file).to_owned());
        }
    }

    for candidate in candidates {
        let path = fixtures.join(&candidate);
        if !path.is_file() {
            continue;
        }
        let xml = fs::read_to_string(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let parsed =
            avrolayout::parse(&xml).map_err(|error| format!("{}: {error}", path.display()))?;
        if !parsed.ignored_keys.is_empty() {
            return Err(format!(
                "{}: the build does not model these keys: {}",
                path.display(),
                parsed.ignored_keys.join(", "),
            ));
        }
        return Ok(parsed.layout);
    }

    Err(format!(
        "no `.avrolayout` fixture for layout `{layout}` under {}",
        fixtures.display(),
    ))
}

/// Translates a logical key name into an event.
///
/// Modifiers are prefixes, in the order the oracle importer writes them:
/// `shift+j`, `altgr+e`, `shift+altgr+1`. The key itself keeps its normal
/// virtual key: the engine derives the layout suffix from the modifier state,
/// which is what a held Shift does in the real shell.
fn key_event(key: &str) -> Result<KeyEvent, String> {
    let mut modifiers = Modifiers::default();
    let mut rest = key;
    loop {
        if let Some(tail) = rest.strip_prefix("shift+") {
            modifiers.shift = true;
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix("altgr+") {
            modifiers.ctrl = true;
            modifiers.alt = true;
            rest = tail;
        } else {
            break;
        }
    }
    let vk = match rest {
        "backspace" => BACKSPACE_VK,
        "escape" => ESCAPE_VK,
        "f1" => F1_VK,
        // The oracle capture presses raw virtual key 1 as its "no glyph"
        // control; the engine sees no layout entry and passes the key on.
        "unmapped" => 0x01,
        "space" => SPACE_VK,
        other => vk_for_logical_name(other).ok_or_else(|| format!("unknown key name `{other}`"))?,
    };
    let mut event = KeyEvent::key(vk, Phase::Down);
    event.modifiers = modifiers;
    Ok(event)
}

/// The inverse of [`keymap::legacy_name`] for a corpus's logical key names.
///
/// The corpus spells a key the way the importer does: the legacy base name
/// without `Key_`/`_Normal`, lower-cased (`j`, `oem3`, `num0`). Scanning the
/// named keys once per lookup is fine here; this is the CLI, not the key path.
fn vk_for_logical_name(name: &str) -> Option<u32> {
    for vk in 0x00..=0xFF {
        for suffix in [Suffix::Normal, Suffix::Numpad] {
            let Some(legacy) = keymap::legacy_name(vk, suffix) else {
                continue;
            };
            let base = legacy.strip_prefix("Key_").unwrap_or(&legacy);
            let base = base.strip_suffix("_Normal").unwrap_or(base);
            if base.eq_ignore_ascii_case(name) {
                return Some(vk);
            }
        }
    }
    None
}

/// Replays an edit stream onto a document, in UTF-16 code units.
fn replay(edits: &[Edit]) -> Result<String, String> {
    let mut document = String::new();
    for (index, edit) in edits.iter().enumerate() {
        let mut left = edit.erase as usize;
        while left > 0 {
            let ch = document.chars().next_back().ok_or_else(|| {
                format!("edit {index}: erase goes past the start of the document")
            })?;
            if ch.len_utf16() > left {
                return Err(format!("edit {index}: erase splits a surrogate pair"));
            }
            left -= ch.len_utf16();
            document.pop();
        }
        document.push_str(&edit.insert);
    }
    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
    }

    #[test]
    fn modifier_prefixes_become_modifier_state() {
        let shifted = key_event("shift+s").expect("a shifted key");
        assert_eq!(shifted.vk, 0x53);
        assert!(shifted.modifiers.shift);
        assert!(!shifted.modifiers.ctrl && !shifted.modifiers.alt);

        let alt_gr = key_event("altgr+e").expect("an AltGr key");
        assert_eq!(alt_gr.vk, 0x45);
        assert!(alt_gr.modifiers.ctrl && alt_gr.modifiers.alt);

        let plain = key_event("j").expect("a plain key");
        assert_eq!(plain.modifiers, Modifiers::default());
    }

    fn edit(erase: u32, text: &str) -> ExpectedEdit {
        ExpectedEdit {
            erase,
            text: text.to_owned(),
        }
    }

    fn case(
        id: &str,
        layout: &str,
        style: &str,
        keys: &[&str],
        edits: Vec<ExpectedEdit>,
        text: &str,
    ) -> Case {
        Case {
            id: id.to_owned(),
            layout: layout.to_owned(),
            style: style.to_owned(),
            mode: "unicode".to_owned(),
            keys: keys.iter().map(|key| (*key).to_owned()).collect(),
            expected: Expected {
                edits,
                final_text: text.to_owned(),
            },
            source: Some("hand".to_owned()),
        }
    }

    #[test]
    fn the_shipped_jatiya_fixture_runs_through_the_real_modern_engine() {
        let case = case(
            "t-modern",
            "avro-jatiyo",
            "modern",
            &["j", "g", "k"],
            vec![edit(0, "ক"), edit(0, "্"), edit(0, "ত")],
            "ক্ত",
        );
        assert_eq!(run_case(&case, &fixtures(), None), None);
    }

    #[test]
    fn an_old_case_records_a_swallowed_key_as_an_empty_edit() {
        let case = case(
            "t-old",
            "avro-jatiyo",
            "old",
            &["j", "d", "backspace"],
            vec![edit(0, "ক"), edit(0, ""), edit(0, "")],
            "ক",
        );
        assert_eq!(run_case(&case, &fixtures(), None), None);
    }

    #[test]
    fn an_unknown_key_name_is_an_error() {
        let case = case(
            "t-unknown",
            "avro-jatiyo",
            "modern",
            &["sh"],
            vec![edit(0, "ক্ষ")],
            "ক্ষ",
        );
        let error = run_case(&case, &fixtures(), None).expect("the unknown key must be refused");
        assert!(error.contains("unknown key name `sh`"), "{error}");
    }

    #[test]
    fn a_phonetic_layout_runs_on_the_grammar_with_no_fixture() {
        let case = case(
            "t-phonetic",
            "avrophonetic*",
            "modern",
            &["k"],
            vec![edit(0, "ক")],
            "ক",
        );
        // `fixtures` is a directory with no phonetic layout in it, and the case
        // names no style: the router is the only thing that selects the engine.
        assert_eq!(run_case(&case, &fixtures(), None), None);
    }

    #[test]
    fn the_hand_phonetic_corpus_replays_through_the_grammar() {
        // Hand cases are not parity evidence (R-D5), so they stay out of the
        // parity job; this keeps them executed so the grammar cannot drift
        // under them without somebody noticing.
        let from_cwd = Path::new("tests/corpus-phonetic");
        let dir = if from_cwd.is_dir() {
            from_cwd.to_path_buf()
        } else {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus-phonetic")
        };
        let corpus = load_many(&[dir.to_string_lossy().into_owned()]).expect("the corpus loads");
        assert_eq!(corpus.counts().cases, 8);
        assert_eq!(
            corpus.counts().delphi,
            0,
            "no capture backs a phonetic case"
        );
        let report = run(&corpus);
        assert!(report.mismatches.is_empty(), "{:?}", report.mismatches);
        assert_eq!(report.matched, report.total);
    }
    #[test]
    fn logical_names_are_the_inverse_of_the_legacy_names() {
        for (name, vk) in [("j", 0x4A), ("oem3", 0xC0), ("num0", 0x60), ("1", 0x31)] {
            assert_eq!(vk_for_logical_name(name), Some(vk), "{name}");
        }
        assert_eq!(vk_for_logical_name("sh"), None);
        assert_eq!(key_event("backspace").expect("backspace").vk, BACKSPACE_VK);
        assert_eq!(key_event("escape").expect("escape").vk, ESCAPE_VK);
        assert_eq!(key_event("f1").expect("f1").vk, F1_VK);
        assert_eq!(key_event("space").expect("space").vk, SPACE_VK);
    }

    #[test]
    fn replay_counts_utf16_code_units_not_characters() {
        // A non-BMP character is two UTF-16 units; an erase of one is invalid.
        let edits = vec![Edit::replace(0, "𝄞"), Edit::replace(1, "")];
        let error = replay(&edits).expect_err("a split surrogate must be refused");
        assert!(error.contains("splits a surrogate pair"), "{error}");

        let edits = vec![Edit::replace(0, "𝄞"), Edit::replace(2, "ক")];
        assert_eq!(replay(&edits).expect("a whole pair erases"), "ক");
    }

    #[test]
    fn the_shipped_corpus_runs_clean() {
        let corpus = load_many(&[Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/corpus")
            .display()
            .to_string()])
        .expect("the corpus loads");
        let report = run_with(&corpus, &fixtures());
        assert_eq!(
            report.mismatches.len(),
            0,
            "mismatches: {:#?}",
            report.mismatches,
        );
        assert_eq!(report.total, corpus.cases().len());
    }
}
