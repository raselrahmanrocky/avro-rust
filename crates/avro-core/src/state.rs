//! The serialisable engine state (plan §5.2).
//!
//! The state is deliberately explicit and plain data: a crash report or a
//! failing corpus case has to be reproducible from it, so no behaviour may hide
//! in a type the report cannot print.

use avro_layout::{LayoutId, TypingStyle};

use crate::OutputMode;

/// Everything the engine remembers between keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// The active layout.
    pub layout: LayoutId,
    /// The output encoding.
    pub mode: OutputMode,
    /// The typing style of the active layout.
    pub style: TypingStyle,
    /// The logical Unicode text of the word being typed.
    pub word: String,
    /// The ANSI ledger for old/ANSI mode: what has already been emitted.
    pub committed: String,
    /// A pending dead key, if any.
    pub dead_key: Option<DeadKey>,
    /// Which kar is currently buffered.
    pub kar: KarState,
    /// The last character the engine produced; `None` before the first one.
    pub last_char: Option<char>,
    /// Whether the caret sits on a word boundary (after space or enter).
    pub boundary: bool,
}

impl Default for State {
    /// A fresh engine is on a word boundary: there is no half-typed word in
    /// front of the caret, so the first key must not be treated as continuing
    /// one.
    fn default() -> Self {
        Self {
            layout: LayoutId::default(),
            mode: OutputMode::Unicode,
            style: TypingStyle::Modern,
            word: String::new(),
            committed: String::new(),
            dead_key: None,
            kar: KarState::None,
            last_char: None,
            boundary: true,
        }
    }
}

impl State {
    /// Clears everything that depends on the current word, keeping the layout
    /// and the output mode: focus loss, composition cancel, engine reset.
    pub fn reset(&mut self) {
        self.word.clear();
        self.committed.clear();
        self.dead_key = None;
        self.kar = KarState::None;
        self.last_char = None;
        self.boundary = true;
    }
}

/// Which pre-base kar is buffered (plan §5.2, behaviour 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KarState {
    /// No kar buffered.
    #[default]
    None,
    /// `ে` buffered, waiting for the rest of the syllable.
    EKar,
    /// `ি` buffered, waiting for its base consonant in old style.
    IKar,
    /// `ো` buffered: `ে` and `া` split until the syllable commits.
    OiKar,
}

/// A dead key waiting for its base character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeadKey {
    /// The character that opened the dead-key state.
    pub trigger: char,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_state_starts_on_a_word_boundary() {
        let state = State::default();
        assert_eq!(state.layout, LayoutId::default());
        assert_eq!(state.mode, OutputMode::Unicode);
        assert_eq!(state.style, TypingStyle::Modern);
        assert_eq!(state.kar, KarState::None);
        assert!(state.word.is_empty());
        assert!(state.boundary);
    }

    #[test]
    fn reset_clears_the_word_but_keeps_layout_and_mode() {
        let mut state = State {
            layout: LayoutId::from("avro-jatiyo"),
            mode: OutputMode::Ansi,
            style: TypingStyle::Old,
            word: "কথা".to_owned(),
            committed: "K".to_owned(),
            dead_key: Some(DeadKey { trigger: '\\' }),
            kar: KarState::IKar,
            last_char: Some('া'),
            boundary: false,
        };

        state.reset();

        assert_eq!(state.layout, LayoutId::from("avro-jatiyo"));
        assert_eq!(state.mode, OutputMode::Ansi);
        assert_eq!(state.style, TypingStyle::Old);
        assert!(state.word.is_empty());
        assert!(state.committed.is_empty());
        assert_eq!(state.dead_key, None);
        assert_eq!(state.kar, KarState::None);
        assert_eq!(state.last_char, None);
        assert!(state.boundary);
    }
}
