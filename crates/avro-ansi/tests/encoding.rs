//! External ANSI encoding definitions (R-D63): runtime loading from disk and
//! the compiled `Default` fallback.
//!
//! The V1–V7 JSON documents are proprietary external assets and are not
//! embedded in the binary. These tests cover the parts that must hold on a
//! fresh clone with no mapping files at all: the compiled fallback converts,
//! a file found on disk is parsed through `load_ansi_encoding_from_path`, and
//! a missing or malformed file is refused without panicking. Tests that read
//! the local V1–V7 files stand down when they are not present.

use std::path::PathBuf;

use avro_ansi::{
    AnsiVariant, DEFAULT_ENCODING, fallback_encoding, is_default_encoding,
    load_ansi_encoding_from_path, load_encoding_from_json, to_ansi,
};

/// Minimal external mapping file: two hex spellings, one constant reference,
/// a placeholder row, and both replacement lists.
const FIXTURE: &str = r##"{
    "Metadata": { "Encoding": "ANSI test", "Type": "ANSI Encoding", "Version": "1.0" },
    "Constants": {
        "Consonants": {
            "A_Reph": { "UnicodeKey": "", "Value": "" },
            "A_K": { "UnicodeKey": "#$0995", "Value": "#$0058" },
            "A_D": { "UnicodeKey": "#$09A6", "Value": "#$0060" },
            "A_Quote": { "UnicodeKey": "#$201C", "Value": "#$0171" }
        },
        "VowelsAndKars": {
            "A_IKar": { "UnicodeKey": "#$09BF", "Value": "#$0077" },
            "A_UKar1": { "UnicodeKey": "#$09C1", "Value": "#$0079" },
            "A_AA": { "UnicodeKey": "#$0986", "Value": "#$0041#$0076" }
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

fn temp_file(name: &str, contents: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "avro-ansi-encoding-test-{name}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("fixture.json");
    std::fs::write(&path, contents).expect("write fixture");
    path
}

/// The folders a local V1–V7 checkout may be in, for the optional tests.
fn local_mapping_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("AVRO_ANSI_MAPPINGS") {
        dirs.push(PathBuf::from(dir));
    }
    if let Some(dir) = std::env::var_os("AVRO_ASSETS") {
        let root = PathBuf::from(dir);
        dirs.push(root.join("ansi_mappings"));
        dirs.push(root);
    }
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/ansi_mappings"));
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets"));
    dirs
}

fn find_mapping(file_name: &str) -> Option<PathBuf> {
    local_mapping_dirs()
        .into_iter()
        .map(|dir| dir.join(file_name))
        .find(|path| path.is_file())
}

#[test]
fn test_default_fallback_is_the_compiled_bijoy_modern_table() {
    // "Default" is the only label the picker shows when no file is installed.
    assert_eq!(DEFAULT_ENCODING, "Default");
    assert!(is_default_encoding("Default"));
    assert!(is_default_encoding(" default "));
    assert!(is_default_encoding(""));
    assert!(!is_default_encoding("V2 (Bijoy Modern)"));

    // The compiled fallback is the ANSI V2 (Bijoy Modern) / SutonnyMJ table,
    // carrying the V2 definition's own metadata and rules.
    let definition = fallback_encoding();
    assert_eq!(definition.metadata.encoding, "ANSI V2 (Bijoy Modern)");
    assert_eq!(definition.metadata.version, "2.1");
    assert!(definition.metadata.suggested_font.contains("SutonnyMJ"));
    assert_eq!(definition.convert("আ"), "Av");
    assert_eq!(definition.convert("\u{09B9}\u{09CD}\u{09AE}"), "\u{00FE}");
    assert_eq!(
        definition.convert("\u{09AE}\u{09CD}\u{09AE}"),
        "\u{00A4}\u{00A7}"
    );
    assert_eq!(definition.convert("\u{09A6}\u{09CD}\u{09A6}"), "\u{00CF}");
    assert_eq!(definition.convert("চিরদিন"), "wPiw\u{0060}b");
    // V2-specific glyphs that differ from V1: ম্ন -> ¤œ and ণ্ড -> Ð.
    assert_eq!(
        definition.convert("\u{09AE}\u{09CD}\u{09A8}"),
        "\u{00A4}\u{0153}"
    );
    assert_eq!(definition.convert("\u{09A3}\u{09CD}\u{09A1}"), "\u{00D0}");
    // Where the local V2 file exists, the embedded fallback and the file must
    // convert every sample identically.
    if let Some(path) = find_mapping("V2 (Bijoy Modern).json") {
        let from_file = load_ansi_encoding_from_path(&path).expect("V2 loads from disk");
        for sample in [
            "আ",
            "হ্ম",
            "ম্ন",
            "ণ্ড",
            "চিরদিন",
            "চিরদি",
            "রু",
            "ক্ষ্ম",
            "ন্ত্র",
            "দ্দ",
            "স্ফ",
        ] {
            assert_eq!(
                definition.convert(sample),
                from_file.convert(sample),
                "fallback must match V2 for {sample:?}"
            );
        }
    }
    // It is the same table the built-in `to_ansi(…, Bijoy2000)` path uses.
    assert_eq!(
        definition.convert("আমি বাংলা\u{09DF} গান গাই"),
        to_ansi("আমি বাংলা\u{09DF} গান গাই", AnsiVariant::Bijoy2000).unwrap()
    );
    assert!(!definition.constants.is_empty());
}

#[test]
fn test_load_ansi_encoding_from_path_reads_external_file() {
    let path = temp_file("fixture", FIXTURE);
    let definition = load_ansi_encoding_from_path(&path).expect("fixture loads from disk");
    assert_eq!(definition.metadata.encoding, "ANSI test");
    assert_eq!(definition.metadata.version, "1.0");

    // The file's own k glyph is X, not the built-in K.
    assert_eq!(definition.convert("ক"), "X");
    assert_eq!(definition.convert("আ"), "Av");
    // The converter reorders the pre-base ikar in front of its consonant.
    assert_eq!(definition.convert("\u{09A6}\u{09BF}"), "w`");
    assert_eq!(definition.convert("“"), "\u{0171}");
    // A full form the file spells out and its custom post pass.
    assert_eq!(definition.convert("ন্\u{09A4}"), "Z\u{00A5}");
    assert_eq!(definition.convert("কু"), "x");

    // The parsed definition equals the text-in parser's result.
    let from_text = load_encoding_from_json(FIXTURE).expect("text parses");
    assert_eq!(definition.convert("ক"), from_text.convert("ক"));

    if let Some(dir) = path.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn a_missing_or_malformed_file_is_an_error_not_a_panic() {
    let missing = std::env::temp_dir().join("avro-ansi-encoding-test-definitely-missing.json");
    let error = load_ansi_encoding_from_path(&missing).expect_err("missing file");
    assert!(error.to_string().contains("could not be read"), "{error}");

    let broken = temp_file("broken", "not json at all");
    assert!(load_ansi_encoding_from_path(&broken).is_err());
    let no_constants = temp_file("no-constants", r#"{"Metadata": {"Encoding": "test"}}"#);
    assert!(load_ansi_encoding_from_path(&no_constants).is_err());
    let unresolved = temp_file(
        "unresolved",
        r##"{
            "Metadata": { "Encoding": "test" },
            "Constants": { "Consonants": { "A_K": { "UnicodeKey": "#$0995", "Value": "#$0058" } } },
            "PreReplacements": [ { "Key": "#$0995", "Value": "#{A_NoSuchConstant}" } ]
        }"##,
    );
    let error = load_ansi_encoding_from_path(&unresolved).expect_err("unresolved macro");
    assert!(error.to_string().contains("A_NoSuchConstant"), "{error}");

    for path in [broken, no_constants, unresolved] {
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[test]
fn test_load_builtin_encodings() {
    // V1–V7 are external files now, so this test scans the local mapping
    // folders and stands down on a clone without them. When present, every
    // file loads through the runtime path loader without an unresolved macro.
    let files: Vec<PathBuf> = local_mapping_dirs()
        .into_iter()
        .filter(|dir| dir.is_dir())
        .flat_map(|dir| {
            std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .collect::<Vec<_>>()
        })
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with('V'))
        })
        .collect();
    if files.is_empty() {
        eprintln!("no local V1–V7 mapping files: standing down");
        return;
    }
    for path in &files {
        let definition = load_ansi_encoding_from_path(path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert!(
            definition.metadata.encoding.contains("ANSI"),
            "{}",
            path.display()
        );
        assert!(!definition.constants.is_empty(), "{}", path.display());
        assert!(
            !definition.full_form_replacements.is_empty(),
            "{}",
            path.display()
        );
        assert!(!definition.convert("আ").is_empty(), "{}", path.display());
    }
}

#[test]
fn test_v2_sutonnymj_conversion() {
    let Some(path) = find_mapping("V2 (Bijoy Modern).json") else {
        eprintln!("V2 mapping file not present: standing down");
        return;
    };
    let definition = load_ansi_encoding_from_path(&path).expect("V2 parses from disk");
    assert_eq!(definition.convert("আ"), "Av");
    assert_eq!(definition.convert("\u{09B9}\u{09CD}\u{09AE}"), "\u{00FE}");
    assert_eq!(
        definition.convert("\u{09AE}\u{09CD}\u{09AE}"),
        "\u{00A4}\u{00A7}"
    );
    assert_eq!(definition.convert("\u{09A6}\u{09CD}\u{09A6}"), "\u{00CF}");
    assert_eq!(definition.convert("চিরদিন"), "wPiw\u{0060}b");
    assert_eq!(definition.convert("চিরদি"), "wPiw\u{0060}");
}

#[test]
fn test_v1_bijoy2003_conversion() {
    let Some(path) = find_mapping("V1 (Avro & Bijoy 2003).json") else {
        eprintln!("V1 mapping file not present: standing down");
        return;
    };
    let definition = load_ansi_encoding_from_path(&path).expect("V1 parses from disk");
    assert_eq!(definition.convert("আ"), "Av");
    assert_eq!(definition.convert("\u{09B9}\u{09CD}\u{09AE}"), "\u{00FE}");
    assert_eq!(definition.convert("চিরদিন"), "wPiw\u{0060}b");
}

#[test]
fn test_v6_lekhoni_conversion() {
    let Some(path) = find_mapping("V6 (BanglaPedia-Lekhoni).json") else {
        eprintln!("V6 mapping file not present: standing down");
        return;
    };
    let definition = load_ansi_encoding_from_path(&path).expect("V6 parses from disk");
    assert_eq!(definition.convert("আ"), "Av");
    assert_eq!(definition.convert("চিরদিন"), "wPiw\u{0060}b");
    // Lekhoni picks its own দ্দ ligature, distinct from SutonnyMJ's.
    assert_eq!(definition.convert("\u{09A6}\u{09CD}\u{09A6}"), "\u{00F3}");
}
