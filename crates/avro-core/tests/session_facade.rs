//! The facade a shell drives, against the kinds of layout Avro ships.
//!
//! `session.rs`'s own tests use a two-key layout built by hand. These read the
//! real `.avrolayout` fixtures, so the facade is exercised on the data a shell
//! will hand it: every shipped layout opens a session in both styles, the
//! phonetic route still refuses one, and a layout switch mid-word drops the
//! word the way `ResetBuffer` does.

use std::fs;
use std::path::{Path, PathBuf};

use avro_core::dispatch::KeyboardMode;
use avro_core::layout::avrolayout;
use avro_core::{Edit, KeyEvent, LayoutId, OutputMode, Phase, Session, TypingStyle};

/// The fixture directory, from either the repo root or the crate directory.
fn fixtures() -> PathBuf {
    let from_cwd = PathBuf::from("tests/fixtures");
    if from_cwd.is_dir() {
        from_cwd
    } else {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
    }
}

/// The fixture file names, which are the corpus's layout names.
const FIXTURES: &[&str] = &[
    "avro-easy",
    "bijoy-layout",
    "bornona",
    "kyo-arabic",
    "munir-optima",
    "national-jatiya",
    "probhat",
];

/// The layout id the reader assigns: the document's `LayoutName`.
const JATIYA: &str = "National (Jatiya)";
const PROBHAT: &str = "Probhat";

/// The layout the phonetic route claims. No fixture carries it: `avrophonetic*`
/// is the engine's own layout, not a shipped `.avrolayout` document, so the
/// tests name a fixture and rename it.
const PHONETIC: &str = avro_core::dispatch::PHONETIC_LAYOUT_ID;

fn layout(fixture: &str) -> avro_core::layout::Layout {
    let path = fixtures().join(format!("{fixture}.avrolayout"));
    let xml =
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    avrolayout::parse(&xml)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .layout
}

fn down(vk: u32) -> KeyEvent {
    KeyEvent::key(vk, Phase::Down)
}

const VK_J: u32 = 0x4A;
const VK_T: u32 = 0x4B;
const VK_D: u32 = 0x44;
const VK_G: u32 = 0x47;
const VK_BACK: u32 = 0x08;

/// A session with Bengali input on: `SysDefault` would pass every key through.
fn bangla(layout: avro_core::layout::Layout, style: TypingStyle) -> Session {
    let mut session = Session::in_style(layout, style).expect("a fixed layout");
    session.set_keyboard_mode(KeyboardMode::Bangla);
    session
}

#[test]
fn every_shipped_fixed_layout_opens_in_both_styles() {
    for fixture in FIXTURES {
        let layout = layout(fixture);
        for style in [TypingStyle::Modern, TypingStyle::Old] {
            let session = Session::in_style(layout.clone(), style)
                .unwrap_or_else(|error| panic!("{fixture} ({style:?}): {error}"));
            assert_eq!(session.style(), style);
        }
    }
}

#[test]
fn the_phonetic_layout_has_no_session_yet() {
    // `avrophonetic*` routes to an engine that is not ported; the facade says
    // so instead of opening a session that types nothing.
    let mut layout = layout("national-jatiya");
    layout.id = LayoutId::from(PHONETIC);
    let error = Session::new(layout).expect_err("not ported");
    assert!(error.to_string().contains(PHONETIC), "{error}");
}

#[test]
fn the_default_session_passes_every_key_through() {
    let mut session = Session::new(layout("national-jatiya")).expect("fixed layout");
    assert_eq!(session.keyboard_mode(), KeyboardMode::SysDefault);
    for vk in [VK_J, VK_G, VK_BACK] {
        assert_eq!(session.key(down(vk)), Edit::noop(), "{vk}");
    }
}

#[test]
fn a_jatiya_session_types_what_the_engine_types() {
    // The same three presses the ANSI modern case c003102 pins: `j` types `ক`,
    // `g` types `্`, and `t` completes the conjunct through the converter.
    let mut session = bangla(layout("national-jatiya"), TypingStyle::Modern);
    session.set_mode(OutputMode::Ansi);
    assert_eq!(session.key(down(VK_J)).insert, "K");
    assert_eq!(session.key(down(VK_G)).insert, "&");
    // A test query in the middle changes nothing.
    assert_eq!(session.key(KeyEvent::key(VK_J, Phase::Test)), Edit::noop());
    assert_eq!(
        session.key(down(VK_T)).insert,
        "—",
        "t completes the conjunct"
    );
}

#[test]
fn a_layout_switch_mid_word_starts_a_new_word() {
    let mut session = bangla(layout("national-jatiya"), TypingStyle::Modern);
    assert_eq!(session.key(down(VK_J)).insert, "ক");
    session
        .set_layout(layout("probhat"))
        .expect("a fixed layout");
    assert_eq!(session.layout().as_str(), PROBHAT);
    // The word typed on the old layout is forgotten, so this key appends.
    let edit = session.key(down(VK_J));
    assert_eq!(edit.erase, 0);
    assert!(
        !edit.insert.is_empty(),
        "Probhat types its own letter for `j`"
    );
}

#[test]
fn a_refused_switch_leaves_the_session_where_it_was() {
    let mut session = bangla(layout("national-jatiya"), TypingStyle::Old);
    let mut phonetic = layout("probhat");
    phonetic.id = LayoutId::from(PHONETIC);
    assert!(session.set_layout(phonetic).is_err());
    assert_eq!(session.layout().as_str(), JATIYA);
    assert_eq!(session.style(), TypingStyle::Old);
    assert!(!session.key(down(VK_J)).insert.is_empty());
}

#[test]
fn the_two_styles_give_the_old_engines_backspace() {
    // Old style holds a pre-base kar and pops it on backspace (c003002);
    // modern style appends it and rewrites the word (c003102). Same layout,
    // same keys, different edit streams -- which is why the facade keeps two
    // engines rather than one that switches.
    let mut old = bangla(layout("national-jatiya"), TypingStyle::Old);
    old.set_mode(OutputMode::Ansi);
    assert_eq!(old.key(down(VK_J)).insert, "K");
    assert_eq!(old.key(down(VK_D)).insert, "w");
    assert_eq!(old.key(down(VK_BACK)).erase, 1);

    let mut modern = bangla(layout("national-jatiya"), TypingStyle::Modern);
    modern.set_mode(OutputMode::Ansi);
    assert_eq!(modern.key(down(VK_J)).insert, "K");
    let edit = modern.key(down(VK_D));
    assert_eq!((edit.erase, edit.insert.as_str()), (1, "wK"));
}

#[test]
fn a_style_switch_rebuilds_the_engine() {
    let mut session = bangla(layout("national-jatiya"), TypingStyle::Modern);
    assert_eq!(session.key(down(VK_J)).insert, "ক");
    session.set_style(TypingStyle::Old).expect("old style");
    assert_eq!(session.style(), TypingStyle::Old);
    // The modern word is gone: this key starts the old engine's own word.
    assert!(!session.key(down(VK_J)).insert.is_empty());
}

#[test]
fn a_session_keeps_the_id_the_layout_document_carries() {
    // A shell shows `session.layout()` on the Top Bar; it is the layout's own
    // id, not the fixture's file name.
    let session = Session::new(layout("national-jatiya")).expect("fixed layout");
    assert_eq!(session.layout(), &LayoutId::from(JATIYA));
}
