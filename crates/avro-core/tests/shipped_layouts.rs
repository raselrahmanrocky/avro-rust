//! Every `.avrolayout` Avro ships must load through the reader.
//!
//! The fixtures are verbatim copies of `assets/keyboard-layouts/` (preview
//! images emptied, see `tests/fixtures/README.md`), so this test is the claim
//! that the reader supports the shipped layouts rather than the two the corpus
//! happens to exercise most. A layout that stops parsing — a new element, an
//! unknown key name — fails here first.

use std::fs;
use std::path::{Path, PathBuf};

use avro_core::layout::avrolayout;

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
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("avrolayout"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no `.avrolayout` fixtures found");
    paths
}

#[test]
fn every_shipped_layout_parses_without_dropping_keys() {
    for path in layouts() {
        let xml = fs::read_to_string(&path).expect("the fixture is readable");
        let parsed =
            avrolayout::parse(&xml).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert!(
            parsed.ignored_keys.is_empty(),
            "{}: the reader drops {}",
            path.display(),
            parsed.ignored_keys.join(", "),
        );
        assert!(
            !parsed.layout.name.is_empty(),
            "{}: no layout name",
            path.display(),
        );
        assert!(
            !parsed.layout.styles.is_empty(),
            "{}: declares no typing style",
            path.display(),
        );
    }
}

#[test]
fn the_layout_names_are_the_shipped_ones() {
    let mut names: Vec<String> = Vec::new();
    for path in layouts() {
        let xml = fs::read_to_string(&path).expect("the fixture is readable");
        let parsed = avrolayout::parse(&xml).expect("the layout parses");
        names.push(parsed.layout.name.clone());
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
