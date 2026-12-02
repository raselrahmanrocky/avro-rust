//! An engine types with the ANSI mapping it was given (R-D21).
//!
//! A version is a mapping file in the shipped app, so an engine whose mapping
//! changed has to convert every later keystroke with the new table — including
//! the edit it computes for the word already in the buffer.

mod common;

use avro_core::ansi::mapping::Mapping;
use avro_core::{AnsiMapping, Engine, OutputMode};

/// A mapping whose only difference from the built-in table is ক.
const FIXTURE: &str = r##"{
    "Metadata": { "Encoding": "ANSI test" },
    "Constants": {
        "Consonants": { "A_K": { "Value": "#$0058" } }
    }
}"##;

#[test]
fn an_engine_types_with_the_mapping_it_was_given() {
    let mut engine = common::old();
    engine.set_mode(OutputMode::Ansi);
    engine.set_ansi_mapping(AnsiMapping::new(
        Mapping::from_json(FIXTURE).expect("the fixture parses"),
    ));

    let mut screen = common::Screen::default();
    screen.press(&mut engine, "J", false);

    assert_eq!(
        screen.text, "X",
        "ক is the file's `X`, not the built-in `K`"
    );
    assert_eq!(engine.ansi_mapping().encoding, "ANSI test");
}

#[test]
fn the_default_mapping_is_the_built_in_table() {
    let mut engine = common::old();
    engine.set_mode(OutputMode::Ansi);

    let mut screen = common::Screen::default();
    screen.press(&mut engine, "J", false);

    assert_eq!(screen.text, "K");
    assert_eq!(engine.ansi_mapping().encoding, "built-in");
}

#[test]
fn switching_the_mapping_starts_a_new_word() {
    let mut engine = common::old();
    engine.set_mode(OutputMode::Ansi);

    let mut screen = common::Screen::default();
    screen.press(&mut engine, "G", false);
    screen.press(&mut engine, "H", false);
    let typed = screen.text.clone();

    engine.set_ansi_mapping(AnsiMapping::new(
        Mapping::from_json(FIXTURE).expect("the fixture parses"),
    ));
    // The glyphs already on screen came from the old table, so the switch does
    // not re-convert them: the next key appends to what is there.
    screen.press(&mut engine, "J", false);

    assert_eq!(screen.text, format!("{typed}X"));
}
