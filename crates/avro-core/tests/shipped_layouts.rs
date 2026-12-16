//! Every shipped JSON layout must load through the reader.
//!
//! The fixtures carry the same seven layouts the Delphi build shipped, in the
//! JSON schema (`docs/DECISIONS.md` R-D29). A layout that stops parsing — an
//! unknown field, an unknown key name — fails here first.

use std::fs;
use std::path::{Path, PathBuf};

use avro_core::layout::load_json;

/// The fixture directory, from either the repo root or the crate directory.
fn fixtures() -> PathBuf {
    let from_cwd = PathBuf::from("tests/fixtures");
    if from_cwd.is_dir() {
        from_cwd
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
    }
}

/// Every fixture, in a stable order.
fn layouts() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(fixtures())
        .expect("the fixtures directory exists")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no JSON layout fixtures found");
    paths
}

#[test]
fn every_shipped_layout_parses() {
    for path in layouts() {
        let bytes = fs::read(&path).expect("the fixture is readable");
        let layout =
            load_json(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert!(
            !layout.name.is_empty(),
            "{}: no layout name",
            path.display(),
        );
        assert!(
            !layout.styles.is_empty(),
            "{}: declares no typing style",
            path.display(),
        );
    }
}

#[test]
fn the_layout_names_are_the_shipped_ones() {
    let mut names: Vec<String> = Vec::new();
    for path in layouts() {
        let bytes = fs::read(&path).expect("the fixture is readable");
        let layout = load_json(&bytes).expect("the layout parses");
        names.push(layout.name.clone());
    }
    names.sort();
    assert_eq!(
        names,
        vec![
            "Avro Easy",
            "Bijoy Layout",
            "Bornona",
            "Kyo Arabic Easy (Arabic Phonetic)",
            "Munir Optima (uni)",
            "National (Jatiya)",
            "Probhat",
        ],
    );
}
