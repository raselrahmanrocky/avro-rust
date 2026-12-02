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

/// Whether a virtual key is a punctuation key handled by the IME.
///
/// The engine still chooses the punctuation text (Avro Phonetic maps a period
/// to the Bengali danda); this classification only says that the key ends the
/// current composition instead of extending it.
#[must_use]
pub fn is_punctuation(vk: u32) -> bool {
    matches!(vk, 0xBA..=0xC0 | 0xDB..=0xDE)
}

/// Whether a key is the IME's Bengali-mode shortcut.
///
/// `Ctrl+Alt+B` is deliberately distinct from AltGr even though Windows can
/// report both as Ctrl+Alt: the shortcut belongs to this service and must be
/// consumed instead of reaching the application.
#[must_use]
pub fn is_mode_toggle(vk: u32, state: KeyboardState) -> bool {
    state.ctrl && state.alt && !state.win && vk == u32::from(b'B')
}

/// Whether OnTestKeyDown should claim a key for the engine.
///
/// The test callback must not call `ToUnicodeEx`: that call is stateful (a dead
/// key changes what the next call returns), so the shell cannot safely translate
/// a key just to ask. It asks this coarse question instead, and only OnKeyDown
/// translates for real. Claiming too much is harmless: OnKeyDown lets the host
/// have the key when the engine returns a no-op.
///
/// AltGr arrives as Ctrl+Alt and is claimed for fixed layouts; plain shortcuts
/// (Ctrl and the Windows key) and menu accelerators (Alt) are not.
#[must_use]
pub fn wants_key(vk: u32, state: KeyboardState) -> bool {
    if state.win || (state.ctrl && !state.alt) || (state.alt && !state.ctrl) {
        return false;
    }
    matches!(
        vk,
        0x08 // Backspace
            | 0x0D // Enter
            | 0x20 // Space
            | 0x30..=0x39 // Digits
            | 0x41..=0x5A // Letters
            | 0x60..=0x6F // Numpad
            | 0xBA..=0xC0 // OEM punctuation and tilde
            | 0xDB..=0xDE // Brackets, backslash and quotes
    )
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
    fn punctuation_is_classified_independently_of_letters() {
        assert!(is_punctuation(0xBC));
        assert!(is_punctuation(0xDE));
        assert!(!is_punctuation(u32::from(b'A')));
        assert!(!is_punctuation(0x20));
    }

    #[test]
    fn the_mode_toggle_is_distinct_from_altgr() {
        let toggle = KeyboardState {
            ctrl: true,
            alt: true,
            ..KeyboardState::default()
        };
        assert!(is_mode_toggle(u32::from(b'B'), toggle));
        assert!(!is_mode_toggle(u32::from(b'E'), toggle));
        assert!(!is_mode_toggle(
            u32::from(b'B'),
            KeyboardState {
                ctrl: true,
                alt: true,
                win: true,
                ..KeyboardState::default()
            }
        ));
    }

    #[test]
    fn letters_are_claimed_but_shortcuts_and_navigation_are_not() {
        let state = KeyboardState::default();
        assert!(wants_key(0x41, state));
        assert!(wants_key(0x08, state));
        assert!(!wants_key(0x09, state));
        assert!(!wants_key(0x25, state));
        assert!(!wants_key(0x70, state));
        let ctrl = KeyboardState {
            ctrl: true,
            ..KeyboardState::default()
        };
        assert!(!wants_key(0x41, ctrl));
        let alt_gr = KeyboardState {
            ctrl: true,
            alt: true,
            ..KeyboardState::default()
        };
        assert!(wants_key(0x45, alt_gr));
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
