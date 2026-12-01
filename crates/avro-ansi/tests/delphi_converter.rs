//! The Unicode → Bijoy 2000 converter against the Delphi original.
//!
//! The expectations are not written here: they are what
//! `TUnicodeToBijoy2000.Convert` returned, captured with
//! `AvroOracle.exe convert ansi` over every glyph the seven shipped layouts can
//! type plus the sequences the ANSI edit-stream block needs (capture block 15).
//!
//! Two things are checked: that [`avro_ansi::delphi::convert`] — the port of the
//! Delphi pipeline and its table — reproduces those bytes, and which rows
//! `poriborton` gets wrong, because the shipped app converts through the former.

use std::fs;

use avro_ansi::delphi::convert as delphi;
use avro_ansi::delphi::convert_engine as delphi_engine;
use avro_ansi::{AnsiVariant, to_ansi};

/// The captured pairs: Unicode text and the bytes the Delphi converter returned.
fn pairs() -> Vec<(String, String)> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/bijoy2000_converter.tsv"
    );
    let text = fs::read_to_string(path).expect("the captured converter table is readable");
    let mut pairs = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (source, converted) = line
            .split_once('\t')
            .unwrap_or_else(|| panic!("line {}: no tab", index + 1));
        pairs.push((source.to_owned(), converted.to_owned()));
    }
    assert!(pairs.len() > 200, "the table should hold the whole capture");
    pairs
}

#[test]
fn the_ansi_blocks_units_are_what_the_converter_returns() {
    // The units block 11 types (ANSI edit stream, Jatiya, both styles) read back
    // through the converter: `j` is `K`, `j,g` is `K&`, the third press of
    // `j,g,k` answers `—` for the pair `্`+`ত`, and the kar/vowel bytes line up
    // with what the map holds. If the converter drifted, the block would stop
    // making sense even before an engine is ported.
    for (source, expected) in [
        ("ক", "K"),
        ("ক্", "K&"),
        ("র", "i"),
        ("্\u{9a4}", "—"),
        ("ি", "w"),
        ("ই", "B"),
        ("ি\u{995}", "wK"),
        // A reph at the end of the word keeps its ra-phala order.
        ("কর\u{9cd}", "Ki&"),
    ] {
        assert_eq!(delphi(source), expected, "{source:?}");
    }
}

#[test]
fn the_engines_are_unprepared() {
    // The typing engines never call ResetAnsiToDefaults, so the two
    // table-driven full-form stages stay at their inert defaults. The captured
    // ANSI edit streams (oracle/capture/edits.*.11.tsv) are produced in this
    // mode, so the port must keep both pipelines apart.
    for (source, prepared, engine) in [
        ("ক", "K", "K"),
        ("ক্", "K&", "K&"),
        ("ক্ত", "³", "K—"),
        ("ক্,", "K,", "K,"),
        ("ি", "w", "w"),
    ] {
        assert_eq!(delphi(source), prepared, "prepared {source:?}");
        assert_eq!(delphi_engine(source), engine, "engine {source:?}");
    }
}

#[test]
fn the_public_conversion_is_the_port() {
    for (source, _) in pairs() {
        assert_eq!(
            to_ansi(&source, AnsiVariant::Bijoy2000).expect("the built-in variant converts"),
            delphi(&source),
            "{source:?}",
        );
    }
}

#[test]
fn the_port_matches_the_delphi_converter() {
    let mut mismatches = Vec::new();
    for (source, expected) in pairs() {
        let actual = delphi(&source);
        if actual != expected {
            mismatches.push(format!("{source:?}: delphi {expected:?}, port {actual:?}"));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} of {} rows differ:\n{}",
        mismatches.len(),
        pairs().len(),
        mismatches.join("\n"),
    );
}

#[test]
fn poriborton_is_not_the_delphi_table() {
    // The table below is measured, not asserted by design: these are the rows
    // where the built-in `poriborton` conversion and the shipped converter
    // disagree. The port above is what the app must behave like, so this test
    // keeps the difference visible and fails if the dependency starts matching
    // (which would be worth knowing rather than silently drifting) or if it
    // grows.
    let mut differing = Vec::new();
    for (source, expected) in pairs() {
        let outcome = std::panic::catch_unwind(|| poriborton::bijoy2000::unicode_to_bijoy(&source));
        let actual = match outcome {
            Ok(text) => text,
            Err(_) => "<panicked>".to_owned(),
        };
        if actual != expected {
            differing.push(format!(
                "{source:?}: delphi {expected:?}, poriborton {actual:?}"
            ));
        }
    }
    assert_eq!(
        differing.len(),
        16,
        "the measured difference changed:\n{}",
        differing.join("\n"),
    );
    assert!(
        differing.iter().any(|row| row.contains("<panicked>")),
        "poriborton panics on an input a layout can type:\n{}",
        differing.join("\n"),
    );
}
