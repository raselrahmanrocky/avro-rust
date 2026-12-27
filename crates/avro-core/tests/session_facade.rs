//! The facade a shell drives, against the kinds of layout Avro ships.
//!
//! `session.rs`'s own tests use a two-key layout built by hand. These read the
//! real JSON layout fixtures, so the facade is exercised on the data a shell
//! will hand it: every shipped layout opens a session in both styles, the
//! phonetic route opens its own engine, a style a layout does not declare is
//! refused, and a layout switch mid-word drops the word the way `ResetBuffer`
//! does.

use std::fs;
use std::path::{Path, PathBuf};

use avro_core::dispatch::KeyboardMode;
use avro_core::layout::load_json;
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
/// is the engine's own layout, not a shipped layout document, so the
/// tests name a fixture and rename it.
const PHONETIC: &str = avro_core::dispatch::PHONETIC_LAYOUT_ID;

fn layout(fixture: &str) -> avro_core::layout::Layout {
    let path = fixtures().join(format!("{fixture}.layout.json"));
    let bytes = fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    load_json(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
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
fn the_phonetic_layout_opens_its_own_session() {
    // `avrophonetic*` routes to the grammar, which reads keys and not a layout
    // table, so the fixture underneath it does not matter -- and the session
    // must not need a phonetic layout document that does not exist.
    let mut layout = layout("national-jatiya");
    layout.id = LayoutId::from(PHONETIC);
    let mut session = Session::new(layout).expect("the phonetic route has an engine");
    session.set_keyboard_mode(KeyboardMode::Bangla);
    // The same three presses as the modern case c000001: `k` types `ক`, `o`
    // is the kar half of `ো` and holds, and `t` appends `ত`.
    assert_eq!(session.key(down(0x4B)).insert, "ক");
    assert_eq!(session.key(down(0x4F)), Edit::swallow());
    // 0x54 and not `VK_T`: the facet is `t`, and `VK_T` in this file is the
    // virtual key the Jatiya fixture puts `্` on, which the grammar reads as
    // the letter `k`.
    assert_eq!(session.key(down(0x54)).insert, "ত");

    // The word is `kot` -> `কত`; the session hands the shell a list to show
    // above the caret, and the plain transliteration is on it.
    let list = session
        .suggestion(&avro_core::SuggestionOptions::default())
        .expect("the phonetic route suggests");
    assert_eq!(list.phonetic(), "কত");
    assert!(list.texts().any(|text| text == "কত"), "{:?}", list);
}

#[test]
fn a_fixed_layout_has_nothing_to_suggest() {
    // A fixed layout types what its table says; there is no candidate to
    // choose between, so the facade says `None` rather than an empty list.
    let session = bangla(layout("national-jatiya"), TypingStyle::Modern);
    assert!(
        session
            .suggestion(&avro_core::SuggestionOptions::default())
            .is_none()
    );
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
    // A layout that declares no old style is refused rather than run on the
    // modern engine; the session keeps the layout and the word it had.
    let mut modern_only = layout("probhat");
    modern_only.styles = vec![TypingStyle::Modern];
    assert!(session.set_layout(modern_only).is_err());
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
    assert_eq!(
        (edit.erase, edit.insert.as_str()),
        (0, "w"),
        "the kar is emitted at the caret, not attached backwards"
    );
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
