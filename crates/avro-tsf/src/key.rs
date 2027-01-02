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

/// The modifier state the engine should see for the active typing mode.
///
/// In Bangla mode with `ignore_caps_lock` set, Caps Lock is removed before the
/// engine sees the state, so only the physical Shift key chooses the layer.
/// English mode keeps the normal Caps Lock behaviour.
#[must_use]
pub fn mode_state(state: KeyboardState, is_bangla: bool, ignore_caps_lock: bool) -> KeyboardState {
    if is_bangla && ignore_caps_lock {
        KeyboardState {
            caps_lock: false,
            ..state
        }
    } else {
        state
    }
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

/// Whether a key is a punctuation or symbol key that the IME must type itself.
///
/// This is wider than [`is_punctuation`]: it includes the backtick and
/// backslash used by phonetic escaping, the numpad operators, and shift-digit
/// symbols such as `!`, `@` and `#`. Their characters have neutral script
/// properties, so passing them raw lets MS Word move the run to its Latin font
/// slot; the shell writes them through an edit session with the Bengali
/// language property instead.
#[must_use]
pub fn is_symbol_key(vk: u32, state: KeyboardState) -> bool {
    matches!(
        vk,
        0x6A..=0x6F // numpad operators and decimal
            | 0xBA..=0xC0 // OEM punctuation and tilde
            | 0xDB..=0xDF // brackets, backslash, quotes, OEM_8
            | 0xE2 // ISO extra key; backslash on many European layouts
    ) || (matches!(vk, 0x30..=0x39) && state.shift)
}

/// Whether a symbol or punctuation key ends an open phonetic word.
///
/// Backtick, backslash and the ISO extra key are phonetic escapes and stay in
/// the composition so conjunct and escape rules can still see them. Every other
/// punctuation or symbol commits the word together with its own character in a
/// single edit session.
#[must_use]
pub fn ends_phonetic_composition(vk: u32, state: KeyboardState) -> bool {
    matches!(vk, 0x6A..=0x6D | 0x6F | 0xBA..=0xBF | 0xDB | 0xDD | 0xDE)
        || (matches!(vk, 0x30..=0x39) && state.shift)
}

/// The literal character a punctuation key produces when the keyboard layout
/// reports a dead key instead of a character.
///
/// Only the US punctuation layout is needed here: the fallback keeps a dead
/// accent key (for example `'` on a US-International layout) inside the TSF
/// edit session instead of leaking it to the host as `WM_CHAR`.
#[must_use]
pub fn fallback_character(vk: u32, state: KeyboardState) -> Option<char> {
    const DIGITS_SHIFTED: [char; 10] = [')', '!', '@', '#', '$', '%', '^', '&', '*', '('];
    const PUNCTUATION: [(u32, char, char); 12] = [
        (0xBA, ';', ':'),
        (0xBB, '=', '+'),
        (0xBC, ',', '<'),
        (0xBD, '-', '_'),
        (0xBE, '.', '>'),
        (0xBF, '/', '?'),
        (0xC0, '`', '~'),
        (0xDB, '[', '{'),
        (0xDC, '\\', '|'),
        (0xDD, ']', '}'),
        (0xDE, '\'', '"'),
        (0xE2, '\\', '|'),
    ];

    match vk {
        0x30..=0x39 => Some(if state.shift {
            DIGITS_SHIFTED[(vk - 0x30) as usize]
        } else {
            char::from_u32(u32::from(b'0') + (vk - 0x30)).expect("a digit is a character")
        }),
        0x60..=0x69 => char::from_u32(u32::from(b'0') + (vk - 0x60)),
        0x6A => Some('*'),
        0x6B => Some('+'),
        0x6C => Some(','),
        0x6D => Some('-'),
        0x6E => Some('.'),
        0x6F => Some('/'),
        _ => PUNCTUATION
            .iter()
            .find(|(code, _, _)| *code == vk)
            .map(|(_, plain, shifted)| if state.shift { *shifted } else { *plain }),
    }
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
            } else if vk == 0xBE && produced == Some('.') && !state.shift {
                // A second period completes the double danda inside the same
                // composition; the partner slash for `./` is no longer possible.
                Some(PendingTransition::Extend(PendingPunctuation::Dot))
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

/// Whether a key could ever produce text for the engine.
///
/// This is the **coarse** question — "may the engine see this key at all" — and
/// it is deliberately permissive: it includes `Space`, `Enter` and `Backspace`,
/// which only mean something while a composition is open. Whether this key, in
/// this state, is actually the service's to take is [`claims_key`]'s question,
/// and the sink must ask that one (R-D43).
///
/// The test callback must not call `ToUnicodeEx`: that call is stateful (a dead
/// key changes what the next call returns), so the shell cannot safely translate
/// a key just to ask. It asks this coarse question instead, and only OnKeyDown
/// translates for real.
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
            | 0xDB..=0xDF // Brackets, backslash, quotes and OEM_8
            | 0xE2 // ISO extra key; backslash on many European layouts
    )
}

/// Whether a key may start a word, which is the only thing the sink may claim
/// when it holds no composition.
///
/// `Space`, `Enter`, `Backspace` and `Tab` are the host's keys while no word is
/// in progress: `Enter` sends a message and `Space` types a space, and neither
/// has anything for the engine to finish. [`wants_key`] answers "could this key
/// ever produce text", which is a different question.
#[must_use]
pub fn starts_word(vk: u32) -> bool {
    matches!(
        vk,
        0x30..=0x39 // Digits
            | 0x41..=0x5A // Letters
            | 0x60..=0x6F // Numpad
            | 0xBA..=0xC0 // OEM punctuation and tilde
            | 0xDB..=0xDF // Brackets, backslash, quotes and OEM_8
            | 0xE2 // ISO extra key; backslash on many European layouts
    )
}

/// The navigation keys the candidate list owns while it is on screen.
///
/// These are not in [`wants_key`] because they never produce text, but an open
/// list still takes them: `Up`/`Down` walk the rows, `PageUp`/`PageDown` flip a
/// page and `Enter` commits the highlighted row.
#[must_use]
fn is_list_key(vk: u32) -> bool {
    matches!(
        vk,
        0x26 // Up
            | 0x28 // Down
            | 0x21 // PageUp
            | 0x22 // PageDown
            | 0x0D // Enter
    )
}

/// Whether the key sink has any business with `vk`.
///
/// `composing` is whether an open composition holds the word in progress and
/// `list_shown` whether the candidate list is on screen.
///
/// **With no word in progress the sink owns no text**, so a control key belongs
/// to the host: `Enter` must reach the application and `Space` must be typed by
/// it. Claiming them anyway is what broke `amar`, `Space`, `Enter` in Telegram
/// Desktop — the test phase said "mine" for `Enter`, the host never saw the key,
/// and the message was never sent. `wants_key` knows those keys can produce
/// text; this function knows whether *this* key, in *this* state, is the
/// service's to take (R-D43).
#[must_use]
pub fn claims_key(vk: u32, state: KeyboardState, composing: bool, list_shown: bool) -> bool {
    if list_shown && (wants_key(vk, state) || is_list_key(vk)) {
        // An open list owns its navigation, its commit keys and every key that
        // could narrow it.
        return true;
    }
    if composing {
        // An open word finishes, cancels or extends on any key it claims.
        return wants_key(vk, state) || composition_boundary(vk, state).is_some();
    }
    // No word: only a key that can start one is the service's.
    wants_key(vk, state) && starts_word(vk)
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
            transition_pending_punctuation(PendingPunctuation::Dot, 0xBE, Some('.'), plain),
            Some(PendingTransition::Extend(PendingPunctuation::Dot))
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
    fn punctuation_and_symbol_keys_are_all_claimed_and_ended() {
        let plain = KeyboardState::default();
        let shifted = KeyboardState {
            shift: true,
            ..plain
        };
        for vk in [
            0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xC0, 0xDB, 0xDC, 0xDD, 0xDE, 0xDF, 0xE2, 0x6A,
            0x6B, 0x6D, 0x6E, 0x6F,
        ] {
            assert!(is_symbol_key(vk, plain), "{vk:#x}");
            assert!(wants_key(vk, plain), "{vk:#x}");
            assert!(starts_word(vk), "{vk:#x}");
        }
        assert!(is_symbol_key(0x31, shifted));
        assert!(ends_phonetic_composition(0x31, shifted));
        assert!(is_symbol_key(0x32, shifted));
        assert!(ends_phonetic_composition(0x32, shifted));
        assert_eq!(fallback_character(0x32, shifted), Some('@'));
        assert!(!is_symbol_key(0x31, plain));
        assert!(!ends_phonetic_composition(0xC0, plain));
        assert!(!ends_phonetic_composition(0xDC, plain));
        assert!(!ends_phonetic_composition(0xE2, plain));
        assert!(ends_phonetic_composition(0xBE, plain));
        assert!(ends_phonetic_composition(0xBF, plain));
        assert!(!is_symbol_key(0x41, plain));
        assert_eq!(fallback_character(0xDE, shifted), Some('"'));
        assert_eq!(fallback_character(0xBC, plain), Some(','));
        assert_eq!(fallback_character(0x31, shifted), Some('!'));
        assert_eq!(fallback_character(0xC0, shifted), Some('~'));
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
    fn enter_and_space_belong_to_the_host_when_nothing_is_being_composed() {
        // R-D43, the Telegram bug: `wants_key` says `Enter` can produce text, so
        // a sink that asked it claimed `Enter` even with no word in progress.
        // The application then never saw the key and the message was not sent.
        let plain = KeyboardState::default();
        for vk in [0x0D, 0x20, 0x08] {
            assert!(
                wants_key(vk, plain),
                "{vk:#x} can produce text for an open word"
            );
            assert!(
                !claims_key(vk, plain, false, false),
                "{vk:#x} must reach the host when no word is open"
            );
        }
        // `Tab` is a boundary key but never produces text, so it is never
        // wanted — and never claimed while no word is open.
        assert!(!wants_key(0x09, plain));
        assert!(!claims_key(0x09, plain, false, false));
        // A letter still starts a word, and is the service's.
        assert!(claims_key(0x41, plain, false, false));
        // So does punctuation the engine maps.
        assert!(claims_key(0xBA, plain, false, false));
    }

    #[test]
    fn an_open_word_claims_the_keys_that_finish_it() {
        // While composing, `Enter`, `Space` and the caret keys are the list's and
        // the composition's: that is the working `amar` -> `Enter` path.
        let plain = KeyboardState::default();
        for vk in [0x0D, 0x20, 0x08, 0x25, 0x27] {
            assert!(
                claims_key(vk, plain, true, false),
                "{vk:#x} finishes or moves an open word"
            );
        }
        // Ctrl+Z cancels an open composition, so it is claimed too.
        let ctrl = KeyboardState {
            ctrl: true,
            ..plain
        };
        assert!(claims_key(0x5A, ctrl, true, false));
        // ...but not when there is nothing to cancel.
        assert!(!claims_key(0x5A, ctrl, false, false));
    }

    #[test]
    fn a_shown_candidate_list_claims_its_own_keys() {
        // The list owns the arrows and `Enter` even in the moment before the
        // composition flag is set, so the two never disagree.
        let plain = KeyboardState::default();
        assert!(claims_key(0x0D, plain, false, true));
        assert!(claims_key(0x28, plain, false, true));
    }

    #[test]
    fn the_two_sink_callbacks_ask_the_same_question() {
        // `OnTestKeyDown` and `OnKeyDown` must answer the same way for every
        // key and state; a key claimed by one and refused by the other is how a
        // keystroke is swallowed with no edit behind it.
        let plain = KeyboardState::default();
        for composing in [false, true] {
            for list_shown in [false, true] {
                for vk in [
                    0x08, 0x09, 0x0D, 0x1B, 0x20, 0x25, 0x28, 0x30, 0x41, 0x5A, 0xBA, 0xE2,
                ] {
                    let claimed = claims_key(vk, plain, composing, list_shown);
                    // No state may claim a control key while it owns no text.
                    if !composing && !list_shown && matches!(vk, 0x08 | 0x09 | 0x0D | 0x20) {
                        assert!(!claimed, "{vk:#x} must be the host's");
                    }
                    // A word key is always the service's.
                    if matches!(vk, 0x30 | 0x41 | 0xBA | 0xE2) {
                        assert!(claimed, "{vk:#x} starts a word");
                    }
                }
            }
        }
    }

    #[test]
    fn every_word_key_starts_a_word_but_the_control_keys_do_not() {
        for vk in 0x30..=0x39 {
            assert!(starts_word(vk), "{vk:#x}");
        }
        for vk in 0x41..=0x5A {
            assert!(starts_word(vk), "{vk:#x}");
        }
        for vk in [0x08, 0x09, 0x0D, 0x1B, 0x20, 0x25, 0x26, 0x27, 0x28] {
            assert!(!starts_word(vk), "{vk:#x} is a control key");
        }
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
