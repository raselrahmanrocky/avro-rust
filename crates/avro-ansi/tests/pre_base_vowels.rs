//! Pre-base vowels (e-kar `ে`, oi-kar `ৈ`) and split vowels (o-kar `ো`,
//! ou-kar `ৌ`) in the ANSI converter, checked against the shipped V2 and V6
//! mapping files.
//!
//! ANSI fonts are raw 8-bit typewriter fonts, so a pre-base vowel must come
//! before its consonant and a split vowel must be emitted as its two parts
//! around the cluster. These tests pin that visual order for whole words, a
//! chandrabindu, a conjunct and an oi-kar.

use std::path::PathBuf;

use avro_ansi::{AnsiEncodingDefinition, load_ansi_encoding_from_path};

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

fn load(file_name: &str) -> Option<AnsiEncodingDefinition> {
    let path = local_mapping_dirs()
        .into_iter()
        .map(|dir| dir.join(file_name))
        .find(|path| path.is_file())?;
    Some(load_ansi_encoding_from_path(&path).expect("the mapping file parses"))
}

fn mapping_or_skip(file_name: &str) -> Option<AnsiEncodingDefinition> {
    let definition = load(file_name);
    if definition.is_none() {
        eprintln!("{file_name} not present: standing down");
    }
    definition
}

#[test]
fn test_ansi_initial_vs_medial_ekar_mete() {
    // মেতে = ম + ে + ত + ে: the first e-kar is word-initial (A_EKar1), the
    // second is word-medial (A_EKar2).
    if let Some(v2) = mapping_or_skip("V2 (Bijoy Modern).json") {
        assert_eq!(v2.convert("মেতে"), "\u{2020}g\u{2021}Z");
    }
    if let Some(v6) = mapping_or_skip("V6 (BanglaPedia-Lekhoni).json") {
        assert_eq!(v6.convert("মেতে"), "\u{02C6}gGZ");
    }
}

#[test]
fn test_ansi_initial_vs_medial_ekar_dekhe() {
    // দেখে = দ + ে + খ + ে: the first e-kar is word-initial, the second is
    // word-medial.
    if let Some(v2) = mapping_or_skip("V2 (Bijoy Modern).json") {
        assert_eq!(v2.convert("দেখে"), "\u{2020}\u{0060}\u{2021}L");
    }
    if let Some(v6) = mapping_or_skip("V6 (BanglaPedia-Lekhoni).json") {
        assert_eq!(v6.convert("দেখে"), "\u{02C6}\u{0060}GL");
    }
}

#[test]
fn test_ansi_initial_vs_medial_okar_moder() {
    // মোদের = ম + ো (e-kar + aa-kar) + দ + ে + র. Both e-kars come before their
    // own consonant, and the o-kar splits around ম.
    if let Some(v2) = mapping_or_skip("V2 (Bijoy Modern).json") {
        assert_eq!(v2.convert("মোদের"), "\u{2020}gv\u{2021}\u{0060}i");
    }
    if let Some(v6) = mapping_or_skip("V6 (BanglaPedia-Lekhoni).json") {
        assert_eq!(v6.convert("মোদের"), "\u{02C6}gvG\u{0060}i");
    }
}

#[test]
fn test_ansi_initial_vs_medial_kende() {
    // কেঁদে = ক + ে + ঁ + দ + ে: e-kar before ক, chandrabindu after ক, and the
    // second e-kar before দ.
    if let Some(v2) = mapping_or_skip("V2 (Bijoy Modern).json") {
        assert_eq!(v2.convert("কেঁদে"), "\u{2020}Ku\u{2021}\u{0060}");
    }
    if let Some(v6) = mapping_or_skip("V6 (BanglaPedia-Lekhoni).json") {
        assert_eq!(v6.convert("কেঁদে"), "\u{02C6}KuG\u{0060}");
    }
}

#[test]
fn test_ansi_conjunct_with_ekar() {
    // স্কে = স + ্ + ক + ে: the e-kar precedes the whole conjunct, never sits
    // between its two consonants.
    if let Some(v2) = mapping_or_skip("V2 (Bijoy Modern).json") {
        assert_eq!(v2.convert("স্কে"), "\u{2020}\u{00AF}\u{2039}");
    }
    if let Some(v6) = mapping_or_skip("V6 (BanglaPedia-Lekhoni).json") {
        assert_eq!(v6.convert("স্কে"), "\u{02C6}\u{00D5}\u{2022}");
    }
}

#[test]
fn test_ansi_oikar_kaisyor() {
    // কৈ: the oi-kar glyph precedes ক.
    if let Some(v2) = mapping_or_skip("V2 (Bijoy Modern).json") {
        assert_eq!(v2.convert("কৈ"), "\u{02C6}K");
        // হৈচৈ: the second oi-kar is medial and uses the hanging variant.
        assert_eq!(v2.convert("হৈচৈ"), "\u{02C6}n\u{2030}P");
    }
    if let Some(v6) = mapping_or_skip("V6 (BanglaPedia-Lekhoni).json") {
        assert_eq!(v6.convert("কৈ"), "\u{0160}K");
        assert_eq!(v6.convert("হৈচৈ"), "\u{0160}n\u{2039}P");
    }
}
