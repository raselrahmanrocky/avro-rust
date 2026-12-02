//! The pure half of Win32 key translation (plan WP-07 step 4).
//!
//! TSF hands the shell a virtual key, the modifier state and — after
//! `ToUnicodeEx` — the character the key produced. That is already everything
//! [`KeyEvent`] needs, so this module is where the translation lives, away from
//! COM and away from `unsafe`; the shell's callback is then a few calls and no
//! logic that a test cannot reach.
//!
//! Two rules matter here:
//!
//! 1. **Control characters are not text.** `ToUnicodeEx` answers `0x08` for
//!    Backspace and `0x0D` for Enter; those keys reach the engine through their
//!    virtual key, and a `ch` of `'\r'` would make the phonetic engine type a
//!    carriage return into the word. [`character`] drops them.
//! 2. **A dead key contributes no character.** `ToUnicodeEx` returns `-1` and
//!    keeps the accent in the keyboard state; the adapter passes `None`, and the
//!    shell handles the dead key before the engine. A dead key is part of the
//!    host keyboard, not Bengali text.
//!
//! The phase is passed through unchanged: `OnTestKeyDown` becomes
//! [`Phase::Test`], which every engine answers without mutating.

use avro_core::{KeyEvent, Modifiers, Phase};

/// The modifier state a TSF shell reads from `GetKeyboardState`.
///
/// This is the Win32 view — five independent observations — rather than the
/// engine's [`Modifiers`]: Caps Lock is a toggle, not a held key, and Win32
/// reports it separately. The conversion is the only place the two meet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyboardState {
    /// Shift is held.
    pub shift: bool,
    /// Control is held.
    pub ctrl: bool,
    /// Alt is held (either Alt, or AltGr's left-Alt half).
    pub alt: bool,
    /// The Windows key is held.
    pub win: bool,
    /// Caps Lock is toggled on.
    pub caps_lock: bool,
}

impl From<KeyboardState> for Modifiers {
    fn from(state: KeyboardState) -> Self {
        Self {
            shift: state.shift,
            ctrl: state.ctrl,
            alt: state.alt,
            win: state.win,
            caps_lock: state.caps_lock,
        }
    }
}

/// The character the engine should see for a key.
///
/// `None` for a key that produced nothing and for a control character (Enter,
/// Backspace, Tab, Escape, …); those keys are handled by their virtual key.
/// Space is not a control character and is kept, though every engine handles
/// `VK_SPACE` before it looks at the character.
#[must_use]
pub fn character(produced: Option<char>) -> Option<char> {
    produced.filter(|ch| !ch.is_control())
}

/// Normalises one win32 key observation into an engine event.
///
/// `vk` is passed through as Win32 reports it: the engine's key constants are
/// the Win32 values (`0x08`, `0x20`, `0x41` …), so translating to a private
/// numbering would only add a table to get wrong.
#[must_use]
pub fn event(vk: u32, produced: Option<char>, state: KeyboardState, phase: Phase) -> KeyEvent {
    KeyEvent {
        vk,
        ch: character(produced),
        modifiers: state.into(),
        phase,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_modifier_reaches_the_engine() {
        let state = KeyboardState {
            shift: true,
            ctrl: true,
            alt: true,
            win: true,
            caps_lock: true,
        };
        assert_eq!(
            Modifiers::from(state),
            Modifiers {
                shift: true,
                ctrl: true,
                alt: true,
                win: true,
                caps_lock: true,
            },
        );
    }

    #[test]
    fn a_letter_keeps_its_virtual_key_and_character() {
        let event = event(0x41, Some('a'), KeyboardState::default(), Phase::Down);
        assert_eq!(event.vk, 0x41);
        assert_eq!(event.ch, Some('a'));
        assert_eq!(event.modifiers, Modifiers::default());
        assert_eq!(event.phase, Phase::Down);
    }

    #[test]
    fn control_characters_are_dropped_but_space_survives() {
        for produced in ['\u{8}', '\t', '\r', '\u{1b}', '\u{7f}'] {
            assert_eq!(character(Some(produced)), None, "{produced:?}");
        }
        assert_eq!(character(Some(' ')), Some(' '));
        assert_eq!(character(Some('ক')), Some('ক'));
    }

    #[test]
    fn a_dead_key_is_a_key_event_without_a_character() {
        // The adapter passes `None` when ToUnicodeEx reports a dead key.
        let event = event(0xDE, None, KeyboardState::default(), Phase::Down);
        assert_eq!(event.vk, 0xDE);
        assert_eq!(event.ch, None);
    }

    #[test]
    fn the_test_phase_survives_the_translation() {
        let event = event(0x42, Some('b'), KeyboardState::default(), Phase::Test);
        assert_eq!(event.phase, Phase::Test);
        assert_eq!(event.ch, Some('b'));
    }

    #[test]
    fn a_shifted_punctuation_keeps_the_modifier_and_the_character() {
        let state = KeyboardState {
            shift: true,
            ..KeyboardState::default()
        };
        let event = event(0x31, Some('!'), state, Phase::Down);
        assert_eq!(event.ch, Some('!'));
        assert!(event.modifiers.shift);
    }
}
