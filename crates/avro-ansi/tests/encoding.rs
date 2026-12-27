//! The bundled ANSI encoding documents (R-D61): parsing, loading and
//! conversion through each document's own tables.
//!
//! The seven shipped encodings are JSON documents under `assets/ansi_mappings`
//! (the same files the original app ships). These tests pin that every one of
//! them parses with no unresolved `#$`/`#{…}` notation and that the conversion
//! pipeline runs with the selected document's tables.

use avro_ansi::{
    AnsiVariant, BUILTIN_ENCODINGS, DEFAULT_ENCODING, ansi_encoding_index, builtin_encoding_json,
    load_builtin_encoding, load_builtin_encodings, load_encoding_from_json, to_ansi,
};

#[test]
fn test_load_builtin_encodings() {
    // All seven bundled documents parse without unresolved macro errors.
    let definitions = load_builtin_encodings().expect("every bundled encoding parses");
    assert_eq!(definitions.len(), 7);
    for (definition, label) in definitions.iter().zip(BUILTIN_ENCODINGS.iter()) {
        // The document's own `Metadata.Encoding` names the table, e.g.
        // `ANSI V2 (Bijoy Modern)` for the `V2 (Bijoy Modern)` menu row.
        assert!(
            definition.metadata.encoding.starts_with("ANSI V"),
            "{label}: {}",
            definition.metadata.encoding
        );
        let version: String = label.split_whitespace().next().unwrap_or("").to_lowercase();
        assert!(
            definition
                .metadata
                .encoding
                .to_lowercase()
                .contains(&version),
            "{label}: {}",
            definition.metadata.encoding
        );
        assert!(definition.metadata.kind.contains("ANSI"), "{label}");
        assert!(!definition.constants.is_empty(), "{label}");
        assert!(!definition.full_form_replacements.is_empty(), "{label}");
    }
}

#[test]
fn test_v2_sutonnymj_conversion() {
    // V2 (Bijoy Modern) is the default ANSI encoding.
    assert_eq!(DEFAULT_ENCODING, "V2 (Bijoy Modern)");
    let definition = load_builtin_encoding(DEFAULT_ENCODING).expect("V2 parses");

    // আ (U+0986) -> SutonnyMJ `Av`.
    assert_eq!(definition.convert("আ"), "Av");
    // হ + ্ + ম is the SutonnyMJ ligature U+00FE.
    assert_eq!(definition.convert("\u{09B9}\u{09CD}\u{09AE}"), "\u{00FE}");
    // ম + ্ + ম is two glyphs.
    assert_eq!(
        definition.convert("\u{09AE}\u{09CD}\u{09AE}"),
        "\u{00A4}\u{00A7}"
    );
    // দ + ্ + দ is the ligature U+00CF.
    assert_eq!(definition.convert("\u{09A6}\u{09CD}\u{09A6}"), "\u{00CF}");
    // চিরদিন reorders pre-base kars into SutonnyMJ visual order.
    assert_eq!(definition.convert("চিরদিন"), "wPiw\u{0060}b");
    assert_eq!(definition.convert("চিরদি"), "wPiw\u{0060}");

    // The named variant takes the same path as the label.
    assert_eq!(to_ansi("চিরদিন", AnsiVariant::V2).unwrap(), "wPiw\u{0060}b");
}

#[test]
fn test_v1_bijoy2003_conversion() {
    let definition = load_builtin_encoding("V1 (Avro & Bijoy 2003)").expect("V1 parses");
    assert_eq!(definition.convert("আ"), "Av");
    assert_eq!(definition.convert("\u{09B9}\u{09CD}\u{09AE}"), "\u{00FE}");
    assert_eq!(definition.convert("চিরদিন"), "wPiw\u{0060}b");
}

#[test]
fn test_v6_lekhoni_conversion() {
    let definition = load_builtin_encoding("V6 (BanglaPedia-Lekhoni)").expect("V6 parses");
    assert_eq!(definition.convert("আ"), "Av");
    assert_eq!(definition.convert("চিরদিন"), "wPiw\u{0060}b");
    // Lekhoni picks its own দ্দ ligature, distinct from SutonnyMJ's.
    assert_eq!(definition.convert("\u{09A6}\u{09CD}\u{09A6}"), "\u{00F3}");
}

#[test]
fn a_label_id_or_metadata_name_resolves_to_the_same_document() {
    let by_label = builtin_encoding_json("V2 (Bijoy Modern)").expect("label");
    let by_id = builtin_encoding_json("v2").expect("id");
    assert_eq!(by_label, by_id);
    assert_eq!(ansi_encoding_index("V2 (Bijoy Modern)"), Some(1));
    assert_eq!(ansi_encoding_index("V2"), Some(1));
    assert_eq!(ansi_encoding_index("v6"), Some(5));
    assert_eq!(ansi_encoding_index("not an encoding"), None);
    assert!(builtin_encoding_json("not an encoding").is_none());
}

#[test]
fn an_invalid_document_is_refused_without_panicking() {
    // Not JSON.
    assert!(load_encoding_from_json("not json").is_err());
    // JSON but no Constants.
    assert!(load_encoding_from_json(r#"{"Metadata": {}}"#).is_err());
    // A document with an unresolved macro reference is refused.
    let unresolved = r##"{
        "Metadata": { "Encoding": "test" },
        "Constants": { "Consonants": { "A_K": { "UnicodeKey": "#$0995", "Value": "#$0058" } } },
        "PreReplacements": [ { "Key": "#$0995", "Value": "#{A_NoSuchConstant}" } ]
    }"##;
    let error = load_encoding_from_json(unresolved).expect_err("unresolved macro");
    assert!(error.to_string().contains("A_NoSuchConstant"), "{error}");
}
