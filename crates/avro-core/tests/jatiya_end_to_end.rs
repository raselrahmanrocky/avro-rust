//! End to end, modern style: a shipped layout, read by the real reader, driven
//! by the real engine.
//!
//! The document and the edit stream are checked separately: the document proves
//! the erase counts and the inserts agree with each other, the stream proves the
//! rules were followed rather than a plausible word produced.

mod common;

use avro_core::{Edit, Engine, KeyEvent, Modifiers, OutputMode, Phase};
use common::{Screen, key, modern};

const VK_BACK: u32 = 0x08;
const VK_SPACE: u32 = 0x20;

#[test]
fn a_word_of_consonants_is_typed_in_order() {
    let mut engine = modern();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "V", true); // ল
    screen.press(&mut engine, "M", false); // ম

    assert_eq!(screen.text, "কলম");
    assert_eq!(engine.buffer(), "কলম");
    assert!(
        screen.edits.iter().all(|edit| edit.erase == 0),
        "a word of consonants only appends",
    );
}

#[test]
fn kars_and_an_anusvara_follow_their_consonants() {
    let mut engine = modern();
    let mut screen = Screen::default();

    screen.press(&mut engine, "F", false); // ব
    screen.press(&mut engine, "H", false); // া
    screen.press(&mut engine, "Q", true); // ং
    screen.press(&mut engine, "V", true); // ল
    screen.press(&mut engine, "H", false); // া

    assert_eq!(screen.text, "বাংলা");
    assert_eq!(engine.buffer(), "বাংলা");
}

#[test]
fn a_pre_base_kar_is_stored_after_its_consonant() {
    let mut engine = modern();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "D", false); // ি

    assert_eq!(screen.text, "কি", "Unicode stores the kar logically after");
    assert_eq!(screen.edits[1].insert, "ি");
    assert_eq!(screen.edits[1].erase, 0);
}

#[test]
fn a_hasanta_and_a_consonant_form_a_conjunct() {
    let mut engine = modern();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "G", false); // ্
    screen.press(&mut engine, "K", false); // ত

    assert_eq!(screen.text, "ক্ত");
    assert_eq!(engine.buffer(), "ক্ত");
}

#[test]
fn an_e_kar_and_an_aa_kar_rewrite_the_kar() {
    let mut engine = modern();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "C", false); // ে
    assert_eq!(screen.text, "কে");

    screen.press(&mut engine, "H", false); // া
    assert_eq!(screen.text, "কো", "ে + া is the ো kar");
    assert_eq!(screen.edits[2].erase, 1);
    assert_eq!(screen.edits[2].insert, "ো");
}

#[test]
fn a_kar_with_no_consonant_in_front_becomes_a_vowel() {
    let mut engine = modern();
    let mut screen = Screen::default();

    screen.press(&mut engine, "H", false); // া at a word start

    assert_eq!(screen.text, "আ");
    assert_eq!(screen.edits[0].insert, "আ");
}

#[test]
fn backspace_erases_one_character_of_the_live_word() {
    let mut engine = modern();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "V", true); // ল
    screen.press(&mut engine, "M", false); // ম
    screen.press_vk(&mut engine, VK_BACK, false);

    assert_eq!(screen.text, "কল");
    assert_eq!(engine.buffer(), "কল");
}

#[test]
fn a_space_commits_the_word_and_leaves_the_delimiter_to_the_host() {
    let mut engine = modern();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false);
    screen.press_vk(&mut engine, VK_SPACE, false);

    assert_eq!(screen.text, "ক", "the word stays on screen");
    assert_eq!(engine.buffer(), "", "the engine forgets the word");
    assert_eq!(engine.committed(), "ক ");
    assert!(!screen.edits[1].swallow, "the host types the space");
}

#[test]
fn the_layout_is_the_one_the_tests_think_it_is() {
    // Pins the keys the other tests rely on, so a fixture change fails here
    // instead of turning a word into a different word.
    let layout = common::layout();
    let state = avro_core::layout::keymap::KeyState::plain();
    assert_eq!(
        layout.character_for(key("J"), state),
        Some("ক"),
        "J is the ka key",
    );
    assert_eq!(
        layout.character_for(key("V"), state),
        Some("র"),
        "V is the ra key",
    );
}

fn press<E: Engine>(engine: &mut E, vk: u32) -> Edit {
    engine.key(KeyEvent {
        vk,
        ch: None,
        modifiers: Modifiers::default(),
        phase: Phase::Down,
    })
}

#[test]
fn ansi_committed_backspace_erases_the_space_then_the_word() {
    // Captured from the Delphi engine: the leading space is part of the
    // committed text, so the engine erases it and then the word, rather
    // than leaving either to the host.
    let mut engine = modern();
    engine.set_mode(OutputMode::Ansi);
    press(&mut engine, key("J"));
    press(&mut engine, VK_SPACE);
    let space = press(&mut engine, VK_BACK);
    assert_eq!((space.erase, space.insert.as_str()), (1, ""));
    let word = press(&mut engine, VK_BACK);
    assert_eq!((word.erase, word.insert.as_str()), (1, ""));
}

#[test]
fn ansi_committed_conjunct_is_reshaped_after_the_space() {
    let mut engine = modern();
    engine.set_mode(OutputMode::Ansi);
    for letter in ["J", "G", "K"] {
        press(&mut engine, key(letter));
    }
    press(&mut engine, VK_SPACE);
    let space = press(&mut engine, VK_BACK);
    assert_eq!((space.erase, space.insert.as_str()), (1, ""));
    let conjunct = press(&mut engine, VK_BACK);
    assert_eq!((conjunct.erase, conjunct.insert.as_str()), (1, "&"));
}
