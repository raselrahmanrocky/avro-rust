//! End to end, old style: the same shipped layout, the other engine.
//!
//! Old style is where pre-base kars are held in memory until their consonant
//! arrives, so most of these tests are about *when* text appears rather than
//! which text: a kar press that emits nothing, a backspace that cancels instead
//! of deleting, a consonant that spends the kar it took.

mod common;

use common::{Screen, old};

const VK_BACK: u32 = 0x08;
const VK_SPACE: u32 = 0x20;

#[test]
fn a_pre_base_kar_waits_for_its_consonant() {
    let mut engine = old();
    let mut screen = Screen::default();

    screen.press(&mut engine, "D", false); // ি — buffered, nothing on screen
    assert_eq!(screen.text, "", "old style emits nothing for a lone kar");
    assert_eq!(engine.pending_kar(), Some('ি'));
    assert!(screen.edits[0].swallow, "the key is consumed");

    screen.press(&mut engine, "J", false); // ক takes the kar
    assert_eq!(screen.text, "কি");
    assert_eq!(screen.edits[1].insert, "কি");
    assert_eq!(engine.pending_kar(), None, "the kar is spent");
}

#[test]
fn the_same_kar_pressed_twice_commits_it() {
    let mut engine = old();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "D", false); // ি — buffered
    assert_eq!(screen.text, "ক");

    screen.press(&mut engine, "D", false); // ি again: commit
    assert_eq!(screen.text, "কি");
    assert_eq!(screen.edits[2].insert, "ি");
}

#[test]
fn backspace_cancels_a_pending_kar_without_deleting_text() {
    let mut engine = old();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "D", false); // ি — buffered
    screen.press_vk(&mut engine, VK_BACK, false);

    assert_eq!(screen.text, "ক", "the screen does not change");
    assert!(
        screen.edits[2].swallow,
        "and the host must not delete anything",
    );
    assert_eq!(engine.pending_kar(), None);

    // The next backspace is a normal one and takes the consonant.
    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(screen.text, "");
}

#[test]
fn a_pending_kar_joins_the_conjunct() {
    let mut engine = old();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "D", false); // ি — buffered
    screen.press(&mut engine, "G", false); // ্
    assert_eq!(screen.text, "ক্");

    screen.press(&mut engine, "M", false); // ম completes it
    assert_eq!(screen.text, "ক্মি");
}

#[test]
fn a_space_flushes_the_pending_kar() {
    let mut engine = old();
    let mut screen = Screen::default();

    screen.press(&mut engine, "D", false); // ি — buffered
    screen.press_vk(&mut engine, VK_SPACE, false);

    // The engine types the kar; the space itself is the host's (captured from
    // the Delphi engine, corpus case c000208), so it is not in the edit stream.
    assert_eq!(screen.text, "ি", "the kar becomes text before the space");
    assert_eq!(engine.pending_kar(), None);
}

#[test]
fn double_hasanta_becomes_a_zwnj() {
    let mut engine = old();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "G", false); // ্
    screen.press(&mut engine, "G", false); // ্ again

    assert_eq!(screen.text, "ক্\u{200C}");
}

#[test]
fn consonant_first_typing_still_composes_the_kars() {
    let mut engine = old();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "C", false); // ে — buffered
    assert_eq!(screen.text, "ক");

    screen.press(&mut engine, "H", false); // া completes it as ো
    assert_eq!(screen.text, "কো");
}

#[test]
fn a_chandrabindu_before_a_hasanta_keeps_the_sign_after_it() {
    let mut engine = old();
    let mut screen = Screen::default();

    screen.press(&mut engine, "J", false); // ক
    screen.press(&mut engine, "Z", false); // ঁ
    screen.press(&mut engine, "G", false); // ্
    assert_eq!(screen.text, "কঁ্");

    screen.press(&mut engine, "X", false); // ো — the sign goes in front of the ঁ
    assert_eq!(screen.text, "কোঁ");
    assert_eq!(
        screen.edits[3].erase, 2,
        "the hasanta and the ঁ are re-typed"
    );
    assert_eq!(screen.edits[3].insert, "োঁ");
}

#[test]
fn backspace_erases_a_reph_whole() {
    let mut engine = old();
    let mut screen = Screen::default();

    screen.press(&mut engine, "V", false); // র
    screen.press(&mut engine, "G", false); // ্
    screen.press(&mut engine, "J", false); // ক — র্ + ক is a reph tail
    assert_eq!(screen.text, "র্ক");

    screen.press_vk(&mut engine, VK_BACK, false);
    assert_eq!(
        screen.text, "ক",
        "the reph goes, the letter it sat on stays"
    );
    assert_eq!(screen.edits[3].erase, 3);
    assert_eq!(screen.edits[3].insert, "ক");
}

#[test]
fn a_joiner_after_a_reph_is_kept() {
    let mut engine = old();
    let mut screen = Screen::default();

    screen.press(&mut engine, "V", false); // র
    screen.press(&mut engine, "G", false); // ্
    assert_eq!(screen.text, "র্");

    screen.press(&mut engine, "OEM3", true); // ZWJ
    assert_eq!(screen.text, "র্\u{200D}");
}

#[test]
fn both_engines_read_the_same_layout_the_same_way() {
    // The two engines differ in *when* text appears, not in which keys carry
    // which characters: a plain consonant word must come out identical.
    let mut m = common::modern();
    let mut modern_screen = Screen::default();
    let mut o = old();
    let mut old_screen = Screen::default();

    for screen in [&mut modern_screen, &mut old_screen] {
        let _ = screen;
    }
    modern_screen.press(&mut m, "J", false);
    modern_screen.press(&mut m, "V", true);
    modern_screen.press(&mut m, "M", false);

    old_screen.press(&mut o, "J", false);
    old_screen.press(&mut o, "V", true);
    old_screen.press(&mut o, "M", false);

    assert_eq!(modern_screen.text, "কলম");
    assert_eq!(old_screen.text, "কলম");
    assert_eq!(modern_screen.text, old_screen.text);
}
