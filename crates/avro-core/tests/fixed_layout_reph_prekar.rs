//! Reph (`র্`) placement and pre-base kar conjunct formation in fixed layouts.
//!
//! These tests drive the shipped National (Jatiya) studio layout through
//! [`Session`] with the exact keys the layout maps to the letters in the
//! sequences. Both typing styles go through the same studio fixed engine, so
//! each expectation is checked for modern and old style alike; TSF and the
//! low-level hook both consume this same session.

use avro_core::dispatch::KeyboardMode;
use avro_core::layout::{Layout, load_json};
use avro_core::{Edit, KeyEvent, Modifiers, Phase, Session, TypingStyle};

const STUDIO_JATIYA: &str = include_str!("../../../tests/fixtures/studio/jatiya.json");

/// The shipped National (Jatiya) studio layout.
fn layout() -> Layout {
    load_json(STUDIO_JATIYA.as_bytes()).expect("the National studio layout parses")
}

/// Applies a fixed-layout edit to the document the way a shell does.
fn apply(document: &mut String, edit: &Edit) {
    let units: Vec<u16> = document.encode_utf16().collect();
    let keep = units.len().saturating_sub(edit.erase as usize);
    let mut text = String::from_utf16(&units[..keep]).expect("a valid prefix");
    text.push_str(&edit.insert);
    *document = text;
}

/// Types one key token (`KeyN`, `Shift+KeyN`, ...) into a fresh session and
/// returns the resulting document.
fn typed_in(style: TypingStyle, tokens: &[&str]) -> String {
    let mut session = Session::new(layout()).expect("the National layout opens");
    session
        .set_style(style)
        .expect("the studio layout takes both styles");
    session.set_keyboard_mode(KeyboardMode::Bangla);
    let mut document = String::new();
    for token in tokens {
        let (key, shift) = match token.strip_prefix("Shift+") {
            Some(rest) => (rest, true),
            None => (*token, false),
        };
        let vk = avro_layout::studio::studio_vk(key).expect("a studio key name");
        let event = KeyEvent {
            vk,
            ch: None,
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            phase: Phase::Down,
        };
        let edit = session.key(event);
        apply(&mut document, &edit);
    }
    document
}

/// The same key sequence must produce the same text in both styles, since both
/// are handled by `StudioFixedEngine` and exposed to TSF and the hook through
/// the shared [`Session`].
fn assert_typed(tokens: &[&str], expected: &str) {
    for style in [TypingStyle::Modern, TypingStyle::Old] {
        assert_eq!(typed_in(style, tokens), expected, "{style:?}: {tokens:?}");
    }
}

#[test]
fn test_fixed_layout_reph_with_pre_kar_hroshwo_i() {
    // ব + া + ি (pre-kar) + ষ + Reph + ক -> বার্ষিক
    assert_typed(
        &["KeyH", "KeyF", "KeyD", "Shift+KeyN", "Shift+KeyA", "KeyJ"],
        "বার্ষিক",
    );
}

#[test]
fn test_fixed_layout_reph_with_pre_kar_e() {
    // ব + া + ে (pre-kar) + ষ + Reph -> বার্ষে
    assert_typed(
        &["KeyH", "KeyF", "KeyC", "Shift+KeyN", "Shift+KeyA"],
        "বার্ষে",
    );
}

#[test]
fn test_fixed_layout_conjunct_following_pre_kar_hroshwo_i() {
    // ি (pre-kar) + ষ + ্ + ক -> ষ্কি
    assert_typed(&["KeyD", "Shift+KeyN", "KeyG", "KeyJ"], "ষ্কি");
}

#[test]
fn test_fixed_layout_conjunct_following_pre_kar_e() {
    // ে (pre-kar) + স + ্ + ক -> স্কে
    assert_typed(&["KeyC", "KeyN", "KeyG", "KeyJ"], "স্কে");
}

#[test]
fn test_fixed_layout_reph_after_conjunct_and_chandrabindu() {
    // ি + ষ + ্ + ক + Reph -> র্ষ্কি
    assert_typed(
        &["KeyD", "Shift+KeyN", "KeyG", "KeyJ", "Shift+KeyA"],
        "র্ষ্কি",
    );
    // ক + ঁ + Reph -> র্কঁ
    assert_typed(&["KeyJ", "KeyZ", "Shift+KeyA"], "র্কঁ");
}

#[test]
fn test_fixed_layout_multi_consonant_conjunct_after_pre_kar_hroshwo_i() {
    // ি + ষ + ্ + ক + ্ + ম -> ষ্ক্মি
    assert_typed(
        &["KeyD", "Shift+KeyN", "KeyG", "KeyJ", "KeyG", "KeyM"],
        "ষ্ক্মি",
    );
}

#[test]
fn test_fixed_layout_pre_kar_with_sequence_rule_conjunct() {
    // The National layout maps KeyJ + KeyG + Shift+KeyN to the `ক্ষ` rule.
    // A pre-kar typed before the cluster must stay after the rule's output.
    assert_typed(&["KeyC", "KeyJ", "KeyG", "Shift+KeyN"], "ক্ষে");
    assert_typed(&["KeyD", "KeyJ", "KeyG", "Shift+KeyN"], "ক্ষি");
    // Normal order `ক` + `ি` + `্` + `ষ` is the same conjunct.
    assert_typed(&["KeyJ", "KeyD", "KeyG", "Shift+KeyN"], "ক্ষি");
}

#[test]
fn test_fixed_layout_literal_ra_then_hasanta_stays() {
    // A literal `র` followed by the hasanta key is not the reph key: it must
    // stay where it was typed instead of moving in front of the consonant.
    assert_typed(&["KeyJ", "KeyV", "KeyG"], "কর্");
}
