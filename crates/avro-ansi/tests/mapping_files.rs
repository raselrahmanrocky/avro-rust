//! An `Ansi V1` … `Ansi V7` mapping file, loaded the way the app loads one.
//!
//! `delphi_converter.rs` holds the built-in table to the captured bytes. This
//! file covers the other half of the setting: the converter runs from whatever
//! mapping file the user picked, so its glyph table and its replacement lists
//! have to come from that file (R-D21).
//!
//! The second test reads the seven files Avro ships. They are bundled with
//! this crate under `assets/ansi_mappings` (R-D61), and a copy also lives in
//! the app checkout, so the check reads from there when the folder is present
//! and verifies a property instead of a golden: with any of the seven files
//! the converter must return ANSI text — no `#$`/`#{` notation left over and
//! no Bengali code point.

use avro_ansi::delphi::convert_with;
use avro_ansi::mapping::Mapping;

/// Minimal mapping file: two hex spellings, one constant reference, a
/// placeholder row, and both replacement lists.
const FIXTURE: &str = r##"{
    "Metadata": { "Encoding": "ANSI test" },
    "Constants": {
        "Consonants": {
            "A_Reph": { "UnicodeKey": "", "Value": "" },
            "A_K": { "UnicodeKey": "#$0995", "Value": "#$0058" },
            "A_Quote": { "UnicodeKey": "#$201C", "Value": "#$0171" }
        },
        "Symbols": {
            "A_Taka": { "UnicodeKey": "#$09F3", "Value": "#$24" }
        },
        "VowelsAndKars": {
            "A_UKar1": { "UnicodeKey": "#$09C1", "Value": "#$79" },
            "A_AA": { "UnicodeKey": "#$0986", "Value": "#$41#$76" }
        }
    },
    "PreReplacements": [
        { "Key": "#$201C", "Value": "#{A_Quote}", "Comment": "quotes first" }
    ],
    "FullFormReplacements": [
        { "Key": "#$09A8#$09CD#$09A4", "Value": "#$5A#$A5", "Comment": "nta" }
    ],
    "PostReplacements": [
        { "Key": "#$0058#$0079", "Value": "#$0078", "Comment": "final" }
    ]
}"##;

#[test]
fn a_mapping_file_replaces_the_glyph_table() {
    let mapping = Mapping::from_json(FIXTURE).expect("the fixture parses");
    assert_eq!(mapping.encoding, "ANSI test");

    // `#$0058` is the file's glyph for ক — the built-in table has `K`.
    assert_eq!(convert_with(&mapping, "ক"), "X");
    // `#$41#$76` is a two-character value.
    assert_eq!(convert_with(&mapping, "আ"), "Av");
    // A file is an override layer over the compiled table: an empty `Value`
    // keeps the built-in glyph (that is how V3's ৳ still becomes `$`), and a
    // row may name only one side.
    assert_eq!(mapping.glyph("A_Reph"), Mapping::builtin().glyph("A_Reph"));
    assert_eq!(mapping.glyph("A_UKar1"), "y");
    assert_eq!(mapping.glyph("A_Taka"), "$");
    assert_eq!(mapping.glyph("A_Dari"), Mapping::builtin().glyph("A_Dari"));

    // The replacement lists belong to the file: ৳ comes from `Constants` via
    // the derived full forms, and both custom passes run.
    assert_eq!(convert_with(&mapping, "৳"), "$");
    // Pre: the quote becomes the file's `A_Quote` glyph (U+0171).
    assert_eq!(convert_with(&mapping, "“"), "\u{171}");
    assert_eq!(convert_with(&mapping, "ন্\u{9a4}"), "Z\u{a5}");
    // Post: `Xy` collapses to `x`.
    assert_eq!(convert_with(&mapping, "ু"), "y");
    assert_eq!(convert_with(&mapping, "কু"), "x");
}

#[test]
fn a_mapping_file_that_is_not_one_is_an_error() {
    assert!(Mapping::from_json("not json").is_err());
    assert!(Mapping::from_json(r#"{"Metadata": {}}"#).is_err());
}

/// The seven files Avro ships under `assets`, held to the bytes the real
/// converter returns with the same file loaded (`oracle/capture/converted.15.vN`).
///
/// Neither side is in this repository: the tables come from the app checkout
/// and the captures are private output kept beside it, so the test stands down
/// when either is missing (the same assumption `oracle/build.sh` makes).
/// The app's `assets` directory, from `AVRO_ASSETS` (set it to the checkout's
/// `assets` folder) or the historical default.
fn assets_directory() -> std::path::PathBuf {
    std::env::var_os("AVRO_ASSETS").map_or_else(
        || std::path::PathBuf::from(r"C:\Users\rasel\Desktop\Avro-Dev\assets"),
        std::path::PathBuf::from,
    )
}

#[test]
fn every_shipped_mapping_file_matches_its_capture() {
    let assets = assets_directory();
    let assets = assets.as_path();
    if !assets.is_dir() {
        eprintln!("no Avro checkout at {}: standing down", assets.display());
        return;
    }
    let Ok(corpus) = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../oracle/capture/texts.15.tsv"
    )) else {
        eprintln!("no block-15 texts: standing down");
        return;
    };
    let texts: Vec<&str> = corpus
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|line| line.split_once('\t').map(|(_, text)| text))
        .collect();

    let mut checked = 0;
    for entry in std::fs::read_dir(assets).expect("the assets directory reads") {
        let path = entry.expect("an entry").path();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if !name.starts_with('V') || !name.ends_with(".json") {
            continue;
        }
        let json = std::fs::read_to_string(&path).expect("the mapping file reads");
        let mapping = Mapping::from_json(&json).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(
            mapping.constants().len() > 100,
            "{name}: a mapping file registers its glyphs"
        );

        let version = name.split(' ').next().unwrap_or_default().to_lowercase();
        // The captures are the file's own output, so they are private too and
        // not in the repository: without them there is nothing to compare.
        let Ok(capture) = std::fs::read_to_string(format!(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../oracle/capture/converted.15.{}.tsv"
            ),
            version
        )) else {
            eprintln!("no converted.15.{version}.tsv (private): standing down");
            return;
        };
        let want: Vec<&str> = capture
            .trim_start_matches('\u{feff}')
            .lines()
            .filter_map(|line| line.split_once('\t').map(|(_, ansi)| ansi))
            .collect();
        assert_eq!(want.len(), texts.len(), "{name}: same strings as block 15");

        for (text, want) in texts.iter().zip(want.iter()) {
            let ansi = convert_with(&mapping, text);
            assert_eq!(
                &ansi, want,
                "{name}: {text:?} converts the way the file's engine converts it"
            );
        }
        checked += 1;
    }
    assert_eq!(checked, 7, "every shipped ANSI version was checked");
}

/// The mapping files are the owner's, not the repository's (R-D21).
///
/// They ship with the app; anyone with a checkout of this repo must not be
/// able to read V1 … V7's tables. `.gitignore` keeps a stray copy out of a
/// commit; this test fails the build if one is in the tree at all, so the copy
/// is noticed before it is ever staged.
#[test]
fn no_private_mapping_file_lives_in_this_repository() {
    fn scan(directory: &std::path::Path, depth: usize, found: &mut Vec<String>) {
        if depth == 0 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "target" {
                continue;
            }
            // The seven bundled documents live under `assets/ansi_mappings`
            // and are tracked (R-D61); every other directory is scanned.
            if path.is_dir() && name != "ansi_mappings" {
                scan(&path, depth - 1, found);
            } else if is_shipped_mapping_name(&name) {
                found.push(path.display().to_string());
            }
        }
    }

    fn is_shipped_mapping_name(name: &str) -> bool {
        matches!(name.as_bytes().get(1), Some(b'1'..=b'7'))
            && name.starts_with('V')
            && name.ends_with(".json")
    }

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    scan(&root, 6, &mut found);
    assert!(
        found.is_empty(),
        "a copy of the private ANSI mapping files must not be in this repository: {found:?}"
    );
}

/// A capture taken with one of those files is that file's output, so it is
/// private as well (R-D21).
///
/// The files may sit in the working tree — `.gitignore` keeps them out of a
/// commit — so the check asks git what is tracked, and stands down when git or
/// the checkout is not available. The list here mirrors `.gitignore`.
#[test]
fn no_private_mapping_output_is_tracked() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let Ok(output) = std::process::Command::new("git")
        .arg("ls-files")
        .current_dir(&root)
        .output()
    else {
        eprintln!("no git here: standing down");
        return;
    };
    if !output.status.success() {
        eprintln!("not a git checkout: standing down");
        return;
    }
    let tracked = String::from_utf8_lossy(&output.stdout);
    let leaks: Vec<&str> = tracked.lines().filter(|path| is_private(path)).collect();
    assert!(
        leaks.is_empty(),
        "these are derived from the private mapping files and must not be tracked: {leaks:?}"
    );
}

/// The patterns `.gitignore` uses for the private mapping files and their
/// output.
fn is_private(path: &str) -> bool {
    if path.starts_with("assets/ansi_mappings/") {
        return false;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let mapping_file = matches!(name.as_bytes().get(1), Some(b'1'..=b'7'))
        && name.starts_with('V')
        && name.ends_with(".json");
    let converted = name.starts_with("converted.15.v") && name.ends_with(".tsv");
    let version_edits = name.starts_with("edits.")
        && name.contains(".versions.v")
        && path.contains("oracle/capture/");
    mapping_file || converted || version_edits || path.starts_with("tests/corpus-versions/")
}
