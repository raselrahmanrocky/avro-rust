//! Corpus loading, validation and the differential runner (plan §11.2).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use avro_core::{Edit, Engine, KeyEvent, LayoutId, OutputMode, Phase, StubEngine, TypingStyle};
use serde::Deserialize;

/// Virtual key of Backspace, as the shells will normalise it.
const BACKSPACE_VK: u32 = 0x08;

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
        for (index, edit) in case.expected.edits.iter().enumerate() {
            if edit.erase == 0 && edit.text.is_empty() {
                problems.push(format!(
                    "{}: edit {index} erases nothing and inserts nothing",
                    case.id
                ));
            }
        }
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
#[must_use]
pub fn run(corpus: &Corpus) -> RunReport {
    let mut report = RunReport::default();
    for case in corpus.cases() {
        report.total += 1;
        match run_case(case) {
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
fn run_case(case: &Case) -> Option<String> {
    let Some(mode) = OutputMode::parse(&case.mode) else {
        return Some(format!("unknown mode `{}`", case.mode));
    };
    if let Err(error) = TypingStyle::parse(&case.style) {
        return Some(error.to_string());
    }

    let mut engine = StubEngine::new();
    let _ = engine.set_layout(LayoutId::new(case.layout.as_str()));
    engine.set_mode(mode);

    let mut edits = Vec::with_capacity(case.keys.len());
    for key in &case.keys {
        edits.push(engine.key(key_event(key)));
    }

    let document = replay(&edits);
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

/// Translates a logical key name into an event.
fn key_event(key: &str) -> KeyEvent {
    match key {
        "backspace" => KeyEvent::key(BACKSPACE_VK, Phase::Down),
        "space" => KeyEvent::text(' '),
        other => other
            .chars()
            .next()
            .map_or_else(|| KeyEvent::key(0, Phase::Down), KeyEvent::text),
    }
}

/// Replays an edit stream onto a document.
///
/// Phase 0 approximates TSF's UTF-16 unit count with characters: every corpus
/// case today is Bengali BMP text, where the two are the same. The real host
/// model counts code units, and the difference is recorded in
/// `tests/corpus/SCHEMA.md`.
fn replay(edits: &[Edit]) -> String {
    let mut document = String::new();
    for edit in edits {
        let mut kept: Vec<char> = document.chars().collect();
        let keep = kept.len().saturating_sub(edit.erase as usize);
        kept.truncate(keep);
        document = kept.into_iter().collect();
        document.push_str(&edit.insert);
    }
    document
}
