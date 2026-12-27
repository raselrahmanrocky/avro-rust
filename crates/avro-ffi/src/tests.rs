//! The safe half of the ABI: `EngineHandle`, without a single raw pointer.
//!
//! These are the tests that pin behaviour; `tests/abi.rs` pins the same
//! behaviour through the `extern "C"` wrappers, which only add the pointer
//! checks and the panic guard.

use avro_core::dispatch::KeyboardMode;
use avro_core::{OutputMode, TypingSettings};

use crate::handle::EngineHandle;
use crate::*;

const JATIYA: &str = include_str!("../../../tests/fixtures/national-jatiya.layout.json");

/// The same document renamed to the phonetic id, which is the only way the
/// shipped fixtures reach the phonetic engine.
fn phonetic_layout() -> String {
    JATIYA.replace("National (Jatiya)", avro_core::dispatch::PHONETIC_LAYOUT_ID)
}

fn engine(style: avro_style) -> EngineHandle {
    EngineHandle::new(JATIYA, style, "").expect("a shipped layout")
}

fn key(vk: u32) -> avro_key_event {
    avro_key_event {
        vk,
        phase: avro_phase::DOWN as u8,
        ..avro_key_event::default()
    }
}

fn insert_of(edit: &avro_edit) -> &str {
    std::str::from_utf8(&edit.insert[..edit.insert_len as usize]).expect("UTF-8")
}

#[test]
fn a_new_engine_is_off_modern_and_unicode() {
    let engine = engine(avro_style::MODERN);
    assert_eq!(engine.keyboard_mode(), avro_keyboard_mode::SYS_DEFAULT);
    assert_eq!(engine.mode(), avro_output_mode::UNICODE);
    assert_eq!(engine.style(), avro_style::MODERN);
    assert_eq!(engine.layout_id(), "National (Jatiya)");
    assert_eq!(engine.session().keyboard_mode(), KeyboardMode::SysDefault);
}

#[test]
fn bengali_input_types_the_layout() {
    let mut engine = engine(avro_style::MODERN);
    engine.set_keyboard_mode(avro_keyboard_mode::BANGLA);
    let edit = engine.key(key(0x4A)).expect("an edit");
    assert_eq!(insert_of(&edit), "\u{0995}");
    assert_eq!(edit.erase, 0);
    assert_eq!(edit.has_insert, 1);
    assert_eq!(edit.swallow, 1);
}

#[test]
fn ansi_mode_types_the_legacy_stream() {
    let mut engine = engine(avro_style::MODERN);
    engine.set_keyboard_mode(avro_keyboard_mode::BANGLA);
    engine.set_mode(avro_output_mode::ANSI);
    assert_eq!(engine.session().mode(), OutputMode::Ansi);
    let edit = engine.key(key(0x4A)).expect("an edit");
    assert_eq!(insert_of(&edit), "K");
}

#[test]
fn the_two_styles_are_two_engines() {
    let mut old = engine(avro_style::OLD);
    old.set_keyboard_mode(avro_keyboard_mode::BANGLA);
    old.set_mode(avro_output_mode::ANSI);
    assert_eq!(insert_of(&old.key(key(0x4A)).expect("ka")), "K");
    assert_eq!(insert_of(&old.key(key(0x44)).expect("a kar")), "w");
    let back = old.key(key(0x08)).expect("a backspace");
    assert_eq!(back.erase, 1, "old style pops the held kar");
    assert_eq!(back.insert_len, 0);

    let mut modern = engine(avro_style::MODERN);
    modern.set_keyboard_mode(avro_keyboard_mode::BANGLA);
    modern.set_mode(avro_output_mode::ANSI);
    assert_eq!(insert_of(&modern.key(key(0x4A)).expect("ka")), "K");
    let edit = modern.key(key(0x44)).expect("a kar");
    // ANSI typing is append-at-caret: the kar stays after the consonant it was
    // typed after instead of pulling backwards over it.
    assert_eq!(edit.erase, 0);
    assert_eq!(
        insert_of(&edit),
        "w",
        "modern style emits the kar at the caret"
    );
}

#[test]
fn a_layout_from_a_document_opens_in_the_style_it_was_asked_for() {
    // Most shipped fixed layouts work in either style; the engine is chosen by
    // the style the shell asks for, not by the document.
    let mut old = engine(avro_style::OLD);
    assert_eq!(old.style(), avro_style::OLD);
    assert_eq!(old.session().style(), avro_core::TypingStyle::Old);
    // A style switch keeps the layout and starts a new word.
    old.set_style(avro_style::MODERN).expect("both styles");
    assert_eq!(old.style(), avro_style::MODERN);
}

#[test]
fn the_phonetic_layout_opens_a_handle_of_its_own() {
    // Rename a fixed layout to the phonetic id: the route claims it, and the
    // grammar reads keys rather than the document, so the handle types a word
    // the document knows nothing about.
    let phonetic = JATIYA.replace("National (Jatiya)", avro_core::dispatch::PHONETIC_LAYOUT_ID);
    let mut engine = EngineHandle::new(&phonetic, avro_style::MODERN, "").expect("an engine");
    assert_eq!(engine.layout_id(), avro_core::dispatch::PHONETIC_LAYOUT_ID);
    engine.set_keyboard_mode(avro_keyboard_mode::BANGLA);
    assert_eq!(insert_of(&engine.key(key(0x4B)).expect("ka")), "\u{0995}");
    // `o` is the kar half of `ো`, so it holds the word and inserts nothing.
    let held = engine.key(key(0x4F)).expect("a held kar");
    assert_eq!(held.erase, 0);
    assert_eq!(held.insert_len, 0);
    assert_eq!(insert_of(&engine.key(key(0x54)).expect("ta")), "\u{09A4}");
}

#[test]
fn settings_round_trip_and_a_change_keeps_the_safe_defaults() {
    let mut engine = engine(avro_style::MODERN);
    let settings = avro_settings {
        numpad_bangla: 0,
        old_style_reph: 1,
        ..avro_settings::default()
    };
    engine
        .set_settings(settings)
        .expect("this library's struct");
    assert_eq!(engine.settings().old_style_reph, 1);
    assert_eq!(engine.settings().numpad_bangla, 0);
    assert_eq!(engine.settings().size, settings.size);
    assert_eq!(
        engine.session().settings(),
        TypingSettings {
            old_style_reph: true,
            numpad_bangla: false,
            ..TypingSettings::default()
        }
    );
}

#[test]
fn a_learned_choice_round_trips_through_the_abi() {
    // R-D44: the host asks for JSON after a commit and gives one back at
    // activation. The library never opens a file.
    let mut engine = EngineHandle::new(
        &phonetic_layout(),
        avro_style::MODERN,
        avro_core::dispatch::PHONETIC_LAYOUT_ID,
    )
    .expect("the phonetic layout");
    engine.set_keyboard_mode(avro_keyboard_mode::BANGLA);
    assert_eq!(engine.learned_json(), "{}", "a fresh handle knows nothing");

    // A fixed layout keeps no key buffer, so `learn` records nothing there and
    // the explicit form is what a host uses.
    assert!(!engine.learn("আমার"));
    assert!(engine.learn_for("amar", "হামার"));
    assert!(engine.learn_for("amar", "হামার"));

    let json = engine.learned_json();
    assert!(json.contains("হামার"), "{json}");

    // A second handle loads it and ranks the word the first one learned.
    let mut restored = EngineHandle::new(
        &phonetic_layout(),
        avro_style::MODERN,
        avro_core::dispatch::PHONETIC_LAYOUT_ID,
    )
    .expect("the phonetic layout");
    restored.set_keyboard_mode(avro_keyboard_mode::BANGLA);
    assert!(restored.load_learned_json(&json));
    for vk in [0x41, 0x4D, 0x41, 0x52] {
        restored.key(key(vk)).expect("typed");
    }
    let (count, selected) = restored.suggest(&avro_core::SuggestionOptions {
        limit: 40,
        ..avro_core::SuggestionOptions::default()
    });
    assert!(count > 2, "the list is there");
    assert_eq!(selected, 0, "row one is still the preedit");
    assert_eq!(restored.candidate(0), Some("আমার"));
    assert_eq!(restored.candidate(1), Some("হামার"), "the learned word");

    // A file that is not this shape is refused and leaves the store alone.
    let kept = restored.learned_json();
    assert!(!restored.load_learned_json("not json"));
    assert_eq!(restored.learned_json(), kept);
}

#[test]
fn a_short_edit_keeps_the_terminator_zeroed() {
    let edit = avro_edit::from_core(&avro_core::Edit::append("ab")).expect("fits");
    assert_eq!(edit.insert_len, 2);
    assert_eq!(&edit.insert[..4], b"ab\0\0");
}

#[test]
fn the_status_names_are_distinct() {
    let names: Vec<&str> = [
        avro_status::OK,
        avro_status::NULL,
        avro_status::BAD_UTF8,
        avro_status::BAD_ARGUMENT,
        avro_status::LAYOUT,
        avro_status::MAPPING,
        avro_status::PANIC,
        avro_status::EDIT_OVERFLOW,
    ]
    .into_iter()
    .map(avro_status::name)
    .collect();
    let mut unique = names.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), names.len(), "{names:?}");
}
