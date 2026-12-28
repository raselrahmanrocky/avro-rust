//! Stateful kar backspace toggle through [`avro_ansi::delphi::Converter`],
//! verified against the Avro-Dev oracle captures.

use std::fs;

use avro_ansi::delphi::Converter;
use avro_ansi::mapping::Mapping;

const V2_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/ansi_mappings/V2 (Bijoy Modern).json"
);

fn v2_mapping() -> Mapping {
    let text = fs::read_to_string(V2_PATH).expect("V2 mapping file is readable");
    Mapping::from_json(&text).expect("V2 mapping parses")
}

#[test]
fn converter_toggles_u_kar_on_ru_cluster() {
    let mut c = Converter::new(v2_mapping());
    // ত্র + ু -> primary æ
    assert_eq!(c.convert("ত্রু"), "Îæ");
    // Backspace removes the kar -> flips toggle state
    assert_eq!(c.convert("ত্র"), "Î");
    // Retype ু -> alternate y
    assert_eq!(c.convert("ত্রু"), "Îy");
    // Backspace + retype -> primary æ
    assert_eq!(c.convert("ত্র"), "Î");
    assert_eq!(c.convert("ত্রু"), "Îæ");
}

#[test]
fn converter_toggles_uu_kar() {
    let mut c = Converter::new(v2_mapping());
    assert_eq!(c.convert("ত্রূ"), "Îƒ");
    assert_eq!(c.convert("ত্র"), "Î");
    assert_eq!(c.convert("ত্রূ"), "Î~");
    assert_eq!(c.convert("ত্র"), "Î");
    assert_eq!(c.convert("ত্রূ"), "Îƒ");
}

#[test]
fn converter_resets_toggle_on_intervening_char() {
    let mut c = Converter::new(v2_mapping());
    assert_eq!(c.convert("ত্রু"), "Îæ");
    assert_eq!(c.convert("ত্র"), "Î");
    // An intervening consonant clears the pending toggle.
    assert_eq!(c.convert("ত্রক"), "ÎK");
    // Next ু is a fresh entry (primary for ক is z, but here appended after ত্রক).
    // State reset means no alt reuse; just ensure it converts.
    let out = c.convert("ত্রকু");
    assert_eq!(out, "ÎKz", "reset state uses the normal rule");
}
