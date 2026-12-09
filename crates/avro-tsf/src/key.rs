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

/// What the Windows shell must do at an open composition boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompositionBoundary {
    /// End the composition while keeping its visible text, then give the key
    /// to the host.
    ///
    /// The shell takes the key and sends it back after the host has processed
    /// the end of the composition: a host that processes the key in the cycle
    /// that ended the composition still has its insertion point at the
    /// composition start.
    CommitAndPass,
    /// Remove the visible composition, reset the engine buffer, and consume
    /// the key.
    Cancel,
}

/// Classifies a key that needs an explicit composition boundary.
///
/// The classification is deliberately separate from [`wants_key`]: a normal
/// Ctrl shortcut is normally left to the host, but an open IME composition
/// must be committed before the host sees that shortcut. Ctrl+Z and
/// Ctrl+Backspace are cancellations instead: the composing word is removed
/// and the key is consumed.
#[must_use]
pub fn composition_boundary(vk: u32, state: KeyboardState) -> Option<CompositionBoundary> {
    // Caret and deletion navigation must not leave a stale composition at the
    // old caret position. Modifiers do not change the boundary decision: for
    // example Ctrl+Left still moves the host caret and therefore commits
    // first.
    if matches!(
        vk,
        0x25 // Left
            | 0x27 // Right
            | 0x24 // Home
            | 0x23 // End
            | 0x2E // Delete
    ) {
        return Some(CompositionBoundary::CommitAndPass);
    }

    // Ctrl+Alt is AltGr on many layouts. It must not be mistaken for a Ctrl
    // shortcut, especially when the layout maps A/C/X/V/Z/Backspace to text.
    if state.ctrl && !state.alt && !state.win {
        return match vk {
            0x41 | 0x43 | 0x58 | 0x56 => Some(CompositionBoundary::CommitAndPass), // A C X V
            0x5A => Some(CompositionBoundary::Cancel),                             // Z
            0x08 => Some(CompositionBoundary::Cancel),                             // Backspace
            _ => None,
        };
    }

    // Plain document-boundary keys. A modified Space or Tab can be an
    // application shortcut, so only the unmodified form is handled here.
    //
    // Space is deliberately not one of them. A host keeps its caret where the
    // composition started and only moves it after it has processed the end of
    // the composition, which happens after the key that ended it. Letting the
    // host insert the space would put it in front of the committed word. The
    // shell writes the space itself, right after the word, and consumes the
    // key, so the result is the same in every host.
    if !state.ctrl && !state.alt && !state.win {
        return match vk {
            0x09 | 0x0D => Some(CompositionBoundary::CommitAndPass), // Tab Enter
            _ => None,
        };
    }

    None
}

/// A punctuation key whose canonical output can depend on the next key.
///
/// The shell keeps punctuation open long enough to see the rest of a canonical
/// sequence. The grammar renders the complete key buffer, so the states here
/// describe which physical keys may still extend the current composition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingPunctuation {
    /// A run of shifted-semicolon keys. Every colon is a visarga; a following
    /// backtick changes only the last one to an ASCII colon.
    Colon {
        /// How many colons are in the run.
        count: u8,
    },
    /// One comma, which may become `,,`, `,.` or `,..`.
    Comma,
    /// `,,`: plain hasanta.
    Hasanta,
    /// `,.`: hasanta plus ZWNJ.
    HasantaZwnj,
    /// `,..`: hasanta plus ZWJ.
    HasantaZwj,
    /// One unshifted period. A following slash forms the nukta token `./`;
    /// any other key completes the period as a danda.
    Dot,
}

/// What a key does to a pending punctuation sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingTransition {
    /// The key extends the sequence but does not finish it.
    Extend(PendingPunctuation),
    /// The key completes the sequence. `None` means the composition ends;
    /// `Some` keeps it open for the following consonant.
    Complete(Option<PendingPunctuation>),
    /// An ordinary key continues the open hasanta composition.
    Continue,
}

/// Whether a virtual key is a punctuation key handled by the IME.
///
/// The engine still chooses the punctuation text (Avro Phonetic maps a period
/// to the Bengali danda); this classification only says that the key ends the
/// current composition instead of extending it. The numpad decimal is a
/// punctuation boundary too, even though its canonical text is an ASCII full
/// stop rather than a danda.
///
/// The backtick and backslash are phonetic keys, not punctuation boundaries:
/// they must stay in the composition so escaping and conjunct control reach
/// the engine.
#[must_use]
pub fn is_punctuation(vk: u32) -> bool {
    matches!(vk, 0x6E | 0xBA..=0xBF | 0xDB | 0xDD | 0xDE)
}

/// Whether this key starts a pending canonical punctuation sequence.
#[must_use]
pub fn starts_pending_punctuation(
    vk: u32,
    produced: Option<char>,
    state: KeyboardState,
) -> Option<PendingPunctuation> {
    match (vk, produced, state.shift) {
        (0xBA, Some(':'), true) => Some(PendingPunctuation::Colon { count: 1 }),
        (0xBC, Some(','), false) => Some(PendingPunctuation::Comma),
        (0xBE, Some('.'), false) => Some(PendingPunctuation::Dot),
        _ => None,
    }
}

/// Applies a key to the pending canonical punctuation sequence.
///
/// The returned transition tells the shell whether to extend the sequence,
/// complete it, or let the key end it as an ordinary boundary.
#[must_use]
pub fn transition_pending_punctuation(
    pending: PendingPunctuation,
    vk: u32,
    produced: Option<char>,
    state: KeyboardState,
) -> Option<PendingTransition> {
    match pending {
        PendingPunctuation::Colon { count } => {
            if vk == 0xBA && produced == Some(':') && state.shift {
                Some(PendingTransition::Extend(PendingPunctuation::Colon {
                    count: count.saturating_add(1),
                }))
            } else if matches!(produced, Some('\u{200C}' | '\u{200D}')) {
                Some(PendingTransition::Extend(PendingPunctuation::Colon {
                    count,
                }))
            } else if vk == 0xC0 && produced == Some('`') && !state.shift {
                Some(PendingTransition::Complete(None))
            } else {
                None
            }
        }
        PendingPunctuation::Comma => {
            if vk == 0xBC && produced == Some(',') && !state.shift {
                Some(PendingTransition::Complete(Some(
                    PendingPunctuation::Hasanta,
                )))
            } else if vk == 0xBE && produced == Some('.') && !state.shift {
                Some(PendingTransition::Complete(Some(
                    PendingPunctuation::HasantaZwnj,
                )))
            } else {
                None
            }
        }
        PendingPunctuation::Hasanta => ordinary_key(vk).then_some(PendingTransition::Continue),
        PendingPunctuation::HasantaZwnj => {
            if vk == 0xBE && produced == Some('.') && !state.shift {
                Some(PendingTransition::Complete(Some(
                    PendingPunctuation::HasantaZwj,
                )))
            } else {
                ordinary_key(vk).then_some(PendingTransition::Continue)
            }
        }
        PendingPunctuation::HasantaZwj => ordinary_key(vk).then_some(PendingTransition::Continue),
        PendingPunctuation::Dot => {
            if vk == 0xBF && produced == Some('/') && !state.shift {
                Some(PendingTransition::Complete(None))
            } else {
                None
            }
        }
    }
}

/// Whether the key is an ordinary word key rather than punctuation or a
/// navigation key.
#[must_use]
pub fn ordinary_key(vk: u32) -> bool {
    matches!(vk, 0x30..=0x39 | 0x41..=0x5A)
}

/// Derives the pending punctuation state from the keys left in the engine.
///
/// Backspace can remove the key that opened a pending sequence. The engine's
/// key buffer is the source of truth, so the shell reconstructs the state from
/// its suffix instead of guessing from the visible text.
#[must_use]
pub fn pending_from_keys(keys: &str) -> Option<PendingPunctuation> {
    if keys.ends_with(",,") {
        return Some(PendingPunctuation::Hasanta);
    }
    if keys.ends_with(",..") {
        return Some(PendingPunctuation::HasantaZwj);
    }
    if keys.ends_with(",.") {
        return Some(PendingPunctuation::HasantaZwnj);
    }
    if keys.ends_with(',') {
        return Some(PendingPunctuation::Comma);
    }
    if keys.ends_with('.') {
        return Some(PendingPunctuation::Dot);
    }

    let count = keys.chars().rev().take_while(|ch| *ch == ':').count();
    if count == 0 {
        None
    } else {
        Some(PendingPunctuation::Colon {
            count: u8::try_from(count).unwrap_or(u8::MAX),
        })
    }
}

/// The zero-based candidate a plain number-row key selects.
///
/// Only the digits above the letters count: the numpad is data entry, and
/// Shift turns the number row into punctuation rather than a shortcut.
#[must_use]
pub fn candidate_index(vk: u32, state: KeyboardState) -> Option<usize> {
    if state.shift || state.ctrl || state.alt || state.win {
        return None;
    }
    match vk {
        0x31..=0x39 => Some((vk - 0x31) as usize),
        _ => None,
    }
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
    // Ctrl+Alt+B is a normal Windows/application shortcut. Do not confuse it
    // with AltGr merely because Win32 reports AltGr as Ctrl+Alt.
    if state.ctrl && state.alt && vk == u32::from(b'B') {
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
            | 0xE2 // ISO extra key; backslash on many European layouts
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_row_picks_candidates_but_numpad_and_shift_do_not() {
        let plain = KeyboardState::default();
        assert_eq!(candidate_index(0x31, plain), Some(0));
        assert_eq!(candidate_index(0x34, plain), Some(3));
        assert_eq!(candidate_index(0x39, plain), Some(8));
        assert_eq!(candidate_index(0x30, plain), None);
        assert_eq!(candidate_index(0x61, plain), None);
        assert_eq!(candidate_index(0x69, plain), None);

        let shifted = KeyboardState {
            shift: true,
            ..KeyboardState::default()
        };
        assert_eq!(candidate_index(0x31, shifted), None);
    }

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
        assert!(is_punctuation(0x6E));
        assert!(is_punctuation(0xBF));
        assert!(!is_punctuation(0xC0));
        assert!(!is_punctuation(0xDC));
        assert!(!is_punctuation(u32::from(b'A')));
        assert!(!is_punctuation(0x20));
    }

    #[test]
    fn colon_and_comma_start_their_canonical_sequences() {
        let shifted = KeyboardState {
            shift: true,
            ..KeyboardState::default()
        };
        assert_eq!(
            starts_pending_punctuation(0xBA, Some(':'), shifted),
            Some(PendingPunctuation::Colon { count: 1 })
        );
        assert_eq!(
            starts_pending_punctuation(0xBC, Some(','), KeyboardState::default()),
            Some(PendingPunctuation::Comma)
        );
        assert_eq!(
            starts_pending_punctuation(0xBE, Some('.'), KeyboardState::default()),
            Some(PendingPunctuation::Dot)
        );
    }

    #[test]
    fn only_the_exact_partner_transitions_a_pending_sequence() {
        let plain = KeyboardState::default();
        assert_eq!(
            transition_pending_punctuation(
                PendingPunctuation::Colon { count: 1 },
                0xC0,
                Some('`'),
                plain
            ),
            Some(PendingTransition::Complete(None))
        );
        assert_eq!(
            transition_pending_punctuation(
                PendingPunctuation::Colon { count: 1 },
                0xC0,
                Some('~'),
                KeyboardState {
                    shift: true,
                    ..plain
                }
            ),
            None
        );
        assert_eq!(
            transition_pending_punctuation(PendingPunctuation::Comma, 0xBC, Some(','), plain),
            Some(PendingTransition::Complete(Some(
                PendingPunctuation::Hasanta
            )))
        );
        assert_eq!(
            transition_pending_punctuation(
                PendingPunctuation::Comma,
                0xBC,
                Some('<'),
                KeyboardState {
                    shift: true,
                    ..plain
                }
            ),
            None
        );
    }

    #[test]
    fn a_colon_run_and_the_hasanta_forms_extend_correctly() {
        let plain = KeyboardState::default();
        let shifted = KeyboardState {
            shift: true,
            ..plain
        };
        assert_eq!(
            transition_pending_punctuation(
                PendingPunctuation::Colon { count: 1 },
                0xBA,
                Some(':'),
                shifted
            ),
            Some(PendingTransition::Extend(PendingPunctuation::Colon {
                count: 2
            }))
        );
        assert_eq!(
            transition_pending_punctuation(PendingPunctuation::Comma, 0xBE, Some('.'), plain),
            Some(PendingTransition::Complete(Some(
                PendingPunctuation::HasantaZwnj
            )))
        );
        assert_eq!(
            transition_pending_punctuation(PendingPunctuation::HasantaZwnj, 0xBE, Some('.'), plain),
            Some(PendingTransition::Complete(Some(
                PendingPunctuation::HasantaZwj
            )))
        );
    }

    #[test]
    fn a_period_waits_for_the_nukta_slash() {
        let plain = KeyboardState::default();
        let shifted = KeyboardState {
            shift: true,
            ..plain
        };
        assert_eq!(
            transition_pending_punctuation(PendingPunctuation::Dot, 0xBF, Some('/'), plain),
            Some(PendingTransition::Complete(None))
        );
        assert_eq!(
            transition_pending_punctuation(PendingPunctuation::Dot, 0xBF, Some('/'), shifted),
            None
        );
        assert_eq!(
            transition_pending_punctuation(PendingPunctuation::Dot, 0x20, Some(' '), plain),
            None
        );
        assert_eq!(pending_from_keys("k."), Some(PendingPunctuation::Dot));
    }

    #[test]
    fn backspace_restores_the_pending_state_from_the_remaining_keys() {
        assert_eq!(pending_from_keys("k,,"), Some(PendingPunctuation::Hasanta));
        assert_eq!(
            pending_from_keys("k,."),
            Some(PendingPunctuation::HasantaZwnj)
        );
        assert_eq!(
            pending_from_keys("k,.."),
            Some(PendingPunctuation::HasantaZwj)
        );
        assert_eq!(pending_from_keys("k,"), Some(PendingPunctuation::Comma));
        assert_eq!(
            pending_from_keys("k::"),
            Some(PendingPunctuation::Colon { count: 2 })
        );
        assert_eq!(pending_from_keys("k"), None);
    }

    #[test]
    fn an_ordinary_key_continues_an_open_hasanta_composition() {
        let plain = KeyboardState::default();
        assert_eq!(
            transition_pending_punctuation(PendingPunctuation::Hasanta, 0x4B, Some('k'), plain),
            Some(PendingTransition::Continue)
        );
        assert_eq!(
            transition_pending_punctuation(PendingPunctuation::HasantaZwnj, 0x4B, Some('k'), plain),
            Some(PendingTransition::Continue)
        );
        assert_eq!(
            transition_pending_punctuation(PendingPunctuation::HasantaZwj, 0x4B, Some('k'), plain),
            Some(PendingTransition::Continue)
        );
    }

    #[test]
    fn ctrl_alt_b_is_left_for_windows_or_the_application() {
        let shortcut = KeyboardState {
            ctrl: true,
            alt: true,
            ..KeyboardState::default()
        };
        assert!(!wants_key(u32::from(b'B'), shortcut));
        assert!(wants_key(u32::from(b'E'), shortcut));
    }

    #[test]
    fn letters_are_claimed_but_shortcuts_and_navigation_are_not() {
        let state = KeyboardState::default();
        assert!(wants_key(0x41, state));
        assert!(wants_key(0x08, state));
        assert!(wants_key(0xC0, state));
        assert!(wants_key(0xDC, state));
        assert!(wants_key(0xE2, state));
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
    fn shortcut_boundaries_commit_before_the_host_sees_them() {
        let ctrl = KeyboardState {
            ctrl: true,
            ..KeyboardState::default()
        };
        for vk in [0x41, 0x43, 0x58, 0x56] {
            assert_eq!(
                composition_boundary(vk, ctrl),
                Some(CompositionBoundary::CommitAndPass)
            );
        }
    }

    #[test]
    fn undo_and_ctrl_backspace_cancel_the_composition() {
        let ctrl = KeyboardState {
            ctrl: true,
            ..KeyboardState::default()
        };
        assert_eq!(
            composition_boundary(0x5A, ctrl),
            Some(CompositionBoundary::Cancel)
        );
        assert_eq!(
            composition_boundary(0x08, ctrl),
            Some(CompositionBoundary::Cancel)
        );
    }

    #[test]
    fn navigation_and_plain_boundaries_commit_the_composition() {
        let plain = KeyboardState::default();
        for vk in [0x25, 0x27, 0x24, 0x23, 0x2E, 0x09, 0x0D] {
            assert_eq!(
                composition_boundary(vk, plain),
                Some(CompositionBoundary::CommitAndPass)
            );
        }
    }

    #[test]
    fn space_is_written_by_the_shell_instead_of_the_host() {
        // The shell owns the space: it writes it right after the committed
        // word, because the host caret can still sit at the start of the
        // composition when the host would handle the key.
        assert_eq!(composition_boundary(0x20, KeyboardState::default()), None);
    }

    #[test]
    fn altgr_is_not_mistaken_for_a_ctrl_shortcut() {
        let altgr = KeyboardState {
            ctrl: true,
            alt: true,
            ..KeyboardState::default()
        };
        assert_eq!(composition_boundary(0x41, altgr), None);
        assert_eq!(composition_boundary(0x08, altgr), None);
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
