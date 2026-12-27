//! Unicode hasanta/ZWNJ and the ANSI typing pipeline.
//!
//! These tests pin the two fixed-layout behaviours the task mandates:
//! 1. Unicode mode: a hasanta is visible at once, one hasanta joins a
//!    consonant into a conjunct, and a second hasanta emits ZWNJ so the
//!    conjunct is locked.
//! 2. ANSI mode: the full Unicode state machine runs first — auto vowel
//!    forming (`্` + `া` → `আ`), conjuncts and double hasanta all execute
//!    normally — and the canonical text is converted at the output boundary.
//!    The single ANSI exception is a pre-base kar typed after existing text:
//!    it stays at the caret for the next consonant instead of pulling
//!    backwards over the consonant typed before it.

mod common;

use avro_core::dispatch::KeyboardMode;
use avro_core::layout::Layout;
use avro_core::layout::load_json;
use avro_core::layout::studio::studio_vk;
use avro_core::{AnsiMapping, Edit, Engine, KeyEvent, Modifiers, OutputMode, Phase, Session};

const STUDIO_JATIYA: &str = include_str!("../../../tests/fixtures/studio/jatiya.json");

fn studio_layout() -> Layout {
    load_json(STUDIO_JATIYA.as_bytes()).expect("studio jatiya parses")
}

fn studio_session(mode: OutputMode) -> Session {
    let mut session = Session::new(studio_layout()).expect("studio jatiya opens");
    session.set_keyboard_mode(KeyboardMode::Bangla);
    session.set_mode(mode);
    session
}

fn press_studio(session: &mut Session, document: &mut String, edits: &mut Vec<Edit>, key: &str) {
    let vk = studio_vk(key).expect("a studio key");
    let edit = session.key(KeyEvent {
        vk,
        ch: None,
        modifiers: Modifiers::default(),
        phase: Phase::Down,
    });
    apply(document, &edit);
    edits.push(edit);
}

fn apply(document: &mut String, edit: &Edit) {
    let units: Vec<u16> = document.encode_utf16().collect();
    let keep = units.len().saturating_sub(edit.erase as usize);
    let mut fresh = String::from_utf16(&units[..keep]).expect("a valid prefix");
    fresh.push_str(&edit.insert);
    *document = fresh;
}

fn press_legacy<E: Engine>(engine: &mut E, document: &mut String, edits: &mut Vec<Edit>, key: u32) {
    let edit = engine.key(KeyEvent {
        vk: key,
        ch: None,
        modifiers: Modifiers::default(),
        phase: Phase::Down,
    });
    apply(document, &edit);
    edits.push(edit);
}

/// Asserts the Unicode hasanta/ZWNJ behaviour on one engine driven by studio
/// key names.
fn check_studio_hasanta(inputs: &[&str], expected: &str) {
    let mut session = studio_session(OutputMode::Unicode);
    let mut document = String::new();
    let mut edits = Vec::new();
    for key in inputs {
        press_studio(&mut session, &mut document, &mut edits, key);
    }
    assert_eq!(document, expected, "studio keys: {inputs:?}");
    assert_eq!(
        edits[1].insert, "\u{09CD}",
        "the first hasanta must be visible immediately"
    );
}

fn ansi_modern(keys: &[&str]) -> String {
    let mut modern = common::modern();
    modern.set_mode(OutputMode::Ansi);
    let mut document = String::new();
    let mut edits = Vec::new();
    for letter in keys {
        press_legacy(&mut modern, &mut document, &mut edits, common::key(letter));
    }
    document
}

fn ansi_old(keys: &[&str]) -> String {
    let mut old = common::old();
    old.set_mode(OutputMode::Ansi);
    let mut document = String::new();
    let mut edits = Vec::new();
    for letter in keys {
        press_legacy(&mut old, &mut document, &mut edits, common::key(letter));
    }
    document
}

fn ansi_studio(keys: &[&str]) -> String {
    let mut session = studio_session(OutputMode::Ansi);
    let mut document = String::new();
    let mut edits = Vec::new();
    for key in keys {
        press_studio(&mut session, &mut document, &mut edits, key);
    }
    document
}

#[test]
fn test_unicode_single_hasanta_conjunct() {
    // ['দ', '্', 'দ'] -> "দ্দ"
    let expected = "\u{09A6}\u{09CD}\u{09A6}";

    let mut modern = common::modern();
    let mut document = String::new();
    let mut edits = Vec::new();
    for letter in ["L", "G", "L"] {
        press_legacy(&mut modern, &mut document, &mut edits, common::key(letter));
    }
    assert_eq!(document, expected, "modern engine");
    assert_eq!(edits[1].insert, "\u{09CD}", "hasanta is emitted at once");

    let mut old = common::old();
    let mut document = String::new();
    let mut edits = Vec::new();
    for letter in ["L", "G", "L"] {
        press_legacy(&mut old, &mut document, &mut edits, common::key(letter));
    }
    assert_eq!(document, expected, "old engine");

    check_studio_hasanta(&["KeyL", "KeyG", "KeyL"], expected);
}

#[test]
fn test_unicode_double_hasanta_zwnj() {
    // ['ম', '্', '্', 'ম'] -> "ম্\u{200C}ম"
    let expected = "\u{09AE}\u{09CD}\u{200C}\u{09AE}";

    let mut modern = common::modern();
    let mut document = String::new();
    let mut edits = Vec::new();
    for letter in ["M", "G", "G", "M"] {
        press_legacy(&mut modern, &mut document, &mut edits, common::key(letter));
    }
    assert_eq!(document, expected, "modern engine");
    assert_eq!(edits[1].insert, "\u{09CD}");
    assert_eq!(edits[2].insert, "\u{200C}", "second hasanta emits ZWNJ");

    let mut old = common::old();
    let mut document = String::new();
    let mut edits = Vec::new();
    for letter in ["M", "G", "G", "M"] {
        press_legacy(&mut old, &mut document, &mut edits, common::key(letter));
    }
    assert_eq!(document, expected, "old engine");

    check_studio_hasanta(&["KeyM", "KeyG", "KeyG", "KeyM"], expected);
}

#[test]
fn test_ansi_pipeline_auto_vowel_aa() {
    // ['্', 'া'] -> `আ`, the SutonnyMJ glyph `Av`. On the legacy National
    // Jatiya layout the aa-kar sits on `H`; on the studio fixture on `F`.
    let expected = AnsiMapping::builtin().convert("\u{0986}");
    assert_eq!(expected, "Av");

    let modern = ansi_modern(&["G", "H"]);
    assert_eq!(modern, expected, "modern national keys");
    let old = ansi_old(&["G", "H"]);
    assert_eq!(old, expected, "old national keys");

    let studio = ansi_studio(&["KeyG", "KeyF"]);
    assert_eq!(studio, expected, "studio jatiya keys");
}

#[test]
fn test_ansi_pipeline_conjunct_hm() {
    let expected = AnsiMapping::builtin().convert("\u{09B9}\u{09CD}\u{09AE}");
    assert_eq!(expected, "\u{00FE}", "SutonnyMJ হ্ম");

    assert_eq!(ansi_modern(&["I", "G", "M"]), expected, "modern engine");
    assert_eq!(ansi_old(&["I", "G", "M"]), expected, "old engine");
    assert_eq!(
        ansi_studio(&["KeyI", "KeyG", "KeyM"]),
        expected,
        "studio engine"
    );
}

#[test]
fn test_ansi_pipeline_conjunct_mm() {
    let expected = AnsiMapping::builtin().convert("\u{09AE}\u{09CD}\u{09AE}");
    assert_eq!(expected, "\u{00A4}\u{00A7}", "SutonnyMJ ম্ম");

    assert_eq!(ansi_modern(&["M", "G", "M"]), expected, "modern engine");
    assert_eq!(ansi_old(&["M", "G", "M"]), expected, "old engine");
    assert_eq!(
        ansi_studio(&["KeyM", "KeyG", "KeyM"]),
        expected,
        "studio engine"
    );
}

#[test]
fn test_ansi_pipeline_conjunct_dd() {
    let expected = AnsiMapping::builtin().convert("\u{09A6}\u{09CD}\u{09A6}");
    assert_eq!(expected, "\u{00CF}", "SutonnyMJ দ্দ");

    assert_eq!(ansi_modern(&["L", "G", "L"]), expected, "modern engine");
    assert_eq!(ansi_old(&["L", "G", "L"]), expected, "old engine");
    assert_eq!(
        ansi_studio(&["KeyL", "KeyG", "KeyL"]),
        expected,
        "studio engine"
    );
}

#[test]
fn test_ansi_pipeline_double_hasanta_zwnj() {
    // ['দ', '্', '্', 'দ'] stays an explicit hasanta: `দ` + `&` + `দ`.
    let unicode = "\u{09A6}\u{09CD}\u{200C}\u{09A6}";
    let expected = AnsiMapping::builtin().convert(unicode);
    assert_eq!(expected, "\u{0060}\u{0026}\u{0060}", "দ + & + দ");

    assert_eq!(
        ansi_modern(&["L", "G", "G", "L"]),
        expected,
        "modern engine"
    );
    assert_eq!(ansi_old(&["L", "G", "G", "L"]), expected, "old engine");
    assert_eq!(
        ansi_studio(&["KeyL", "KeyG", "KeyG", "KeyL"]),
        expected,
        "studio engine"
    );
}

#[test]
fn test_ansi_no_backward_kar_swap() {
    // Type চিরদিন in visual typewriter order: ি চ র ি দ ন. The second ি is
    // pressed after `র` — it must stay at the caret as a pending kar for the
    // upcoming `দ` and never pull backwards over `র` (which would produce
    // `চিরি` = wPwi). The final screen is convert("চিরদিন") = wPiw`b.
    let expected = AnsiMapping::builtin().convert("চিরদিন");
    assert_eq!(expected, "wPiw\u{0060}b");

    for (name, keys) in [
        ("modern", &["D", "Y", "V", "D", "L", "B"][..]),
        ("old", &["D", "Y", "V", "D", "L", "B"][..]),
        (
            "studio",
            &["KeyD", "KeyY", "KeyV", "KeyD", "KeyL", "KeyB"][..],
        ),
    ] {
        let result = if name == "studio" {
            ansi_studio(keys)
        } else if name == "old" {
            ansi_old(keys)
        } else {
            ansi_modern(keys)
        };
        assert_eq!(result, expected, "{name} engine");
    }

    // The screen right after the pending ি shows the kar at the caret
    // (`wPiw`), never the backward-swapped `wPwi` (`চিরি`).
    let mut modern = common::modern();
    modern.set_mode(OutputMode::Ansi);
    let mut document = String::new();
    let mut edits = Vec::new();
    for letter in ["D", "Y", "V", "D"] {
        press_legacy(&mut modern, &mut document, &mut edits, common::key(letter));
    }
    assert_eq!(document, "wPiw", "the pending ি sits after র, at the caret");
    assert_ne!(document, "wPwi", "the ি must not swap backwards with র");
}
