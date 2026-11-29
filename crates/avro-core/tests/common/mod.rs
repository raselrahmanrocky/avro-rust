//! Shared harness for the layout end-to-end tests.
//!
//! Both engines are driven the same way: the shipped layout is loaded by the
//! real reader, keys are pressed on the layout's own letters, and the returned
//! edits are applied to a document the way a shell must apply them.

#![allow(dead_code)]

use avro_core::layout::Layout;
use avro_core::layout::avrolayout;
use avro_core::layout::keymap::vk_for_base;
use avro_core::{Edit, Engine, KeyEvent, Modifiers, OldEngine, Phase};

const LAYOUT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/national-jatiya.avrolayout"
));

/// Loads the shipped `National (Jatiya)` layout through the reader under test.
pub fn layout() -> Layout {
    let parsed = avrolayout::parse(LAYOUT).expect("the shipped layout parses");
    assert_eq!(parsed.layout.name, "National (Jatiya)");
    assert_eq!(parsed.layout.keys.len(), 203, "188 keys + 15 numpad");
    assert!(
        parsed.ignored_keys.is_empty(),
        "every shipped key name is modelled: {:?}",
        parsed.ignored_keys,
    );
    parsed.layout
}

/// An engine on the shipped layout, modern style.
pub fn modern() -> avro_core::ModernEngine {
    avro_core::ModernEngine::new(layout())
}

/// An engine on the shipped layout, old style.
pub fn old() -> OldEngine {
    OldEngine::new(layout())
}

/// The virtual key a letter sits on, by that letter: a test says `"J"`, not
/// `0x4A`.
pub fn key(base: &str) -> u32 {
    vk_for_base(base).unwrap_or_else(|| panic!("`{base}` is not a named key"))
}

/// The document a shell would show, plus the edits that produced it.
#[derive(Default)]
pub struct Screen {
    pub text: String,
    pub edits: Vec<Edit>,
}

impl Screen {
    /// Types `base`, held with Shift when `shift` is set.
    pub fn press<E: Engine>(&mut self, engine: &mut E, base: &str, shift: bool) {
        self.press_vk(engine, key(base), shift);
    }

    pub fn press_vk<E: Engine>(&mut self, engine: &mut E, vk: u32, shift: bool) {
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
        // The document change is applied whether or not the key is consumed: an
        // edit that passes the key on still carries text (`Edit::passing`).
        self.apply(&edit);
        self.edits.push(edit);
    }

    /// Applies an edit the way a shell must: `erase` UTF-16 units before the
    /// caret, then the replacement text. A key the engine consumed still has to
    /// have its edit applied even when it is empty.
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
