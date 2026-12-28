//! Kar backspace toggle in ANSI mode (V2 mapping), verified against Avro-Dev
//! oracle captures (`oracle/capture`, `oracle/bin/AvroOracle.exe`).
//!
//! Each test drives a shipped layout through the real engine in ANSI mode with a
//! V2 mapping file and checks the screen text at the points the Delphi engine
//! emits its toggle glyphs.

mod common;

use std::fs;

use avro_core::ansi::mapping::Mapping;
use avro_core::{AnsiMapping, Engine, OutputMode};

use common::{Screen, modern, old};

const VK_BACK: u32 = 0x08;

const V2_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/ansi_mappings/V2 (Bijoy Modern).json"
);

fn v2_mapping() -> Mapping {
    let text = fs::read_to_string(V2_PATH).expect("V2 mapping file is readable");
    Mapping::from_json(&text).expect("V2 mapping parses")
}

fn ansi_engine_modern() -> avro_core::ModernEngine {
    let mut engine = modern();
    engine.set_mode(OutputMode::Ansi);
    engine.set_ansi_mapping(AnsiMapping::new(v2_mapping()));
    engine
}

fn ansi_engine_old() -> avro_core::OldEngine {
    let mut engine = old();
    engine.set_mode(OutputMode::Ansi);
    engine.set_ansi_mapping(AnsiMapping::new(v2_mapping()));
    engine
}

#[test]
fn ansi_u_kar_toggle_on_ru_cluster_tra_modern() {
    let mut engine = ansi_engine_modern();
    let mut screen = Screen::default();

    // ত্র
    screen.press(&mut engine, "K", false);
    screen.press(&mut engine, "G", false);
    screen.press(&mut engine, "V", false);
    assert_eq!(screen.text, "Î", "conjunct glyph");

    // ু -> primary æ
    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "Îæ", "primary u-kar");

    // Backspace erases the kar
    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "Î", "kar erased");

    // ু again -> alternate y
    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "Îy", "alternate u-kar");

    // Backspace + ু -> primary æ
    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "Î", "kar erased");
    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "Îæ", "toggles back to primary");
}

#[test]
fn ansi_u_kar_toggle_on_ru_cluster_tra_old() {
    let mut engine = ansi_engine_old();
    let mut screen = Screen::default();

    screen.press(&mut engine, "K", false);
    screen.press(&mut engine, "G", false);
    screen.press(&mut engine, "V", false);
    assert_eq!(screen.text, "Î");

    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "Îæ");

    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "Î");

    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "Îy");

    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "Î");

    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "Îæ");
}

#[test]
fn ansi_u_kar_toggle_on_ru_cluster_dra() {
    let mut engine = ansi_engine_modern();
    let mut screen = Screen::default();

    // দ্র
    screen.press(&mut engine, "L", false);
    screen.press(&mut engine, "G", false);
    screen.press(&mut engine, "V", false);
    assert_eq!(screen.text, "`ª", "conjunct glyph");

    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "`ªæ", "primary u-kar");

    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "`ª", "kar erased");

    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "`ªy", "alternate u-kar");

    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "`ª", "kar erased");

    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "`ªæ", "toggles back to primary");
}

#[test]
fn ansi_u_kar_toggle_on_ru_cluster_bhra() {
    let mut engine = ansi_engine_modern();
    let mut screen = Screen::default();

    // ভ্র : ভ = Shift+F
    screen.press(&mut engine, "F", true);
    screen.press(&mut engine, "G", false);
    screen.press(&mut engine, "V", false);
    assert_eq!(screen.text, "å", "conjunct glyph");

    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "åæ", "primary u-kar");

    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "å", "kar erased");

    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "åy", "alternate u-kar");

    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "å", "kar erased");

    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "åæ", "toggles back to primary");
}

#[test]
fn ansi_u_kar_toggle_on_pure_ra() {
    let mut engine = ansi_engine_modern();
    let mut screen = Screen::default();

    // র
    screen.press(&mut engine, "V", false);
    assert_eq!(screen.text, "i", "ra glyph");

    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "iæ", "primary u-kar");

    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "i", "kar erased");

    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "iy", "alternate u-kar");

    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "i", "kar erased");

    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "iæ", "toggles back to primary");
}

#[test]
fn ansi_uu_kar_toggle() {
    let mut engine = ansi_engine_modern();
    let mut screen = Screen::default();

    // ত্র
    screen.press(&mut engine, "K", false);
    screen.press(&mut engine, "G", false);
    screen.press(&mut engine, "V", false);
    assert_eq!(screen.text, "Î", "conjunct glyph");

    // ূ = Shift+S -> primary ƒ
    screen.press(&mut engine, "S", true);
    assert_eq!(screen.text, "Îƒ", "primary uu-kar");

    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "Î", "kar erased");

    screen.press(&mut engine, "S", true);
    assert_eq!(screen.text, "Î~", "alternate uu-kar");

    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "Î", "kar erased");

    screen.press(&mut engine, "S", true);
    assert_eq!(screen.text, "Îƒ", "toggles back to primary");
}

#[test]
fn toggle_reset_on_intervening_char() {
    let mut engine = ansi_engine_modern();
    let mut screen = Screen::default();

    // ত্র + ু
    screen.press(&mut engine, "K", false);
    screen.press(&mut engine, "G", false);
    screen.press(&mut engine, "V", false);
    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "Îæ", "primary u-kar");

    // Backspace erases the kar
    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "Î", "kar erased");

    // Type an intervening consonant -> toggle state resets; no toggle on next ু
    screen.press(&mut engine, "J", false);
    assert_eq!(screen.text, "ÎK", "consonant appended");

    // State reset: the next ু is a fresh entry, not the alternate.
    screen.press(&mut engine, "S", false);
    assert_eq!(screen.text, "ÎKz", "reset state uses the normal rule");
}
