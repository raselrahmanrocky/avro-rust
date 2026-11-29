//! End to end: a shipped layout, read by the real reader, driven by the real
//! engine.
//!
//! WP 1.2 checked the `.avrolayout` reader against the seven layouts Avro ships
//! and WP 1.3 checked the engine against a synthetic key map; the two were never
//! run together. This test closes that gap with the `National (Jatiya)` layout
//! as a fixture: it loads the file with [`avrolayout::parse`], feeds the parsed
//! [`Layout`](avro_core::layout::Layout) to [`ModernEngine`], types on the
//! layout's own keys, and applies the returned edits to a document the way a
//! shell would.
//!
//! Two things are checked, and they are different:
//!
//! * the **document** ends up holding the word — so the erase counts and the
//!   inserts are consistent with each other;
//! * the **edit stream** is the one the rules prescribe — so a change in erase
//!   behaviour shows up as a failed assertion rather than as text that happens
//!   to look right.
//!
//! The expectations come from the ported rules, not from a Delphi run; see
//! `tests/fixtures/README.md`.

use avro_core::layout::avrolayout;
use avro_core::layout::keymap::vk_for_base;
use avro_core::{Edit, Engine, KeyEvent, ModernEngine, Modifiers, Phase};

const LAYOUT: &str = include_str!("../../../tests/fixtures/national-jatiya.avrolayout");

/// Loads the shipped layout through the reader under test.
fn engine() -> ModernEngine {
    let parsed = avrolayout::parse(LAYOUT).expect("the shipped layout parses");
    assert_eq!(parsed.layout.name, "National (Jatiya)");
    assert_eq!(parsed.layout.keys.len(), 203, "188 keys + 15 numpad");
    assert!(
        parsed.ignored_keys.is_empty(),
        "every shipped key name is modelled: {:?}",
        parsed.ignored_keys,
    );
    ModernEngine::new(parsed.layout)
}

/// The virtual key a letter sits on, by that letter: the test says `"J"`, not
/// `0x4A`.
fn key(base: &str) -> u32 {
    vk_for_base(base).unwrap_or_else(|| panic!("`{base}` is not a named key"))
}

/// The document a shell would show, plus the edits that produced it.
#[derive(Default)]
struct Screen {
    text: String,
    edits: Vec<(u32, String)>,
}

impl Screen {
    /// Types `base`, held with Shift when `shift` is set.
    fn press(&mut self, engine: &mut ModernEngine, base: &str, shift: bool) {
        self.press_vk(engine, key(base), shift);
    }

    fn press_vk(&mut self, engine: &mut ModernEngine, vk: u32, shift: bool) {
        let event = KeyEvent {
            vk,
            ch: None,
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            phase: Phase::Down,
        };
        let edit = engine.key(event);
        self.apply(&edit);
        self.edits.push((edit.erase, edit.insert));
    }

    /// Applies an edit the way a shell must: `erase` UTF-16 units before the
    /// caret, then the replacement text.
    fn apply(&mut self, edit: &Edit) {
        let mut left = edit.erase as usize;
        while left > 0 {
            let ch = self
                .text
                .chars()
                .next_back()
                .expect("a shell cannot erase past the start of the document");
            assert!(
                left >= ch.len_utf16(),
                "an edit must not split a surrogate pair",
            );
            left -= ch.len_utf16();
            self.text.pop();
        }
        self.text.push_str(&edit.insert);
    }
}

#[test]
fn a_word_of_consonants_is_typed_in_order() {
    let mut engine = engine();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "V", true); // ল
    screen.press(&mut engine, "M", false); // ম

    assert_eq!(screen.text, "কলম");
    assert_eq!(engine.buffer(), "কলম");
    assert!(
        screen.edits.iter().all(|(erase, _)| *erase == 0),
        "a word of consonants only appends: {:?}",
        screen.edits,
    );
}

#[test]
fn kars_and_an_anusvara_follow_their_consonants() {
    let mut engine = engine();
    let mut screen = Screen::default();

    screen.press(&mut engine, "F", false); // ব
    screen.press(&mut engine, "H", false); // া
    screen.press(&mut engine, "Q", true); // ং
    screen.press(&mut engine, "V", true); // ল
    screen.press(&mut engine, "H", false); // া

    assert_eq!(screen.text, "বাংলা");
    assert_eq!(engine.buffer(), "বাংলা");
    assert_eq!(screen.edits.len(), 5);
}

#[test]
fn a_pre_base_kar_is_stored_after_its_consonant() {
    let mut engine = engine();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "D", false); // ি

    assert_eq!(screen.text, "কি", "Unicode stores the kar logically after");
    assert_eq!(screen.edits, vec![(0, "ক".to_owned()), (0, "ি".to_owned())],);
}

#[test]
fn a_hasanta_and_a_consonant_form_a_conjunct() {
    let mut engine = engine();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "G", false); // ্
    screen.press(&mut engine, "K", false); // ত

    assert_eq!(screen.text, "ক্ত");
    assert_eq!(engine.buffer(), "ক্ত");
}

#[test]
fn an_e_kar_and_an_aa_kar_rewrite_the_kar() {
    let mut engine = engine();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "C", false); // ে
    assert_eq!(screen.text, "কে");

    screen.press(&mut engine, "H", false); // া
    assert_eq!(screen.text, "কো", "ে + া is the ো kar");
    assert_eq!(
        screen.edits.last(),
        Some(&(1, "ো".to_owned())),
        "the e-kar is erased, not stacked under the new kar",
    );
}

#[test]
fn a_kar_with_no_consonant_in_front_becomes_a_vowel() {
    let mut engine = engine();
    let mut screen = Screen::default();

    screen.press(&mut engine, "H", false); // া at a word start

    assert_eq!(screen.text, "আ");
    assert_eq!(screen.edits, vec![(0, "আ".to_owned())]);
}

#[test]
fn backspace_erases_one_character_of_the_live_word() {
    let mut engine = engine();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "V", true); // ল
    screen.press(&mut engine, "M", false); // ম

    screen.press_vk(&mut engine, 0x08, false); // Backspace

    assert_eq!(screen.text, "কল");
    assert_eq!(engine.buffer(), "কল");
    assert_eq!(screen.edits.last(), Some(&(1, String::new())));
}

#[test]
fn a_space_commits_the_word_and_leaves_the_rest_to_the_host() {
    let mut engine = engine();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false);
    screen.press_vk(&mut engine, 0x20, false); // Space

    assert_eq!(screen.text, "ক", "the word stays on screen");
    assert_eq!(engine.buffer(), "", "the engine forgets the word");
    assert_eq!(engine.committed(), "ক ");
    assert_eq!(screen.edits.last(), Some(&(0, String::new())));
}
