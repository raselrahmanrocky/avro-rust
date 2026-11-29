//! Input events: what a shell hands the engine.

/// A key event, normalised by the shell.
///
/// `vk` is a platform-neutral virtual key; the shell translates the host's key
/// codes into it and into [`ch`](Self::ch). Nothing Windows-specific, nothing
/// macOS-specific crosses this boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvent {
    /// Platform-neutral virtual key, or `0` when only [`ch`](Self::ch) matters.
    pub vk: u32,
    /// The character the key produced, if any.
    pub ch: Option<char>,
    /// Modifier state at the time of the event.
    pub modifiers: Modifiers,
    /// Which phase of the keystroke this is.
    pub phase: Phase,
}

impl KeyEvent {
    /// A plain character event: no virtual key, no modifiers, phase down.
    #[must_use]
    pub fn text(ch: char) -> Self {
        Self {
            vk: 0,
            ch: Some(ch),
            modifiers: Modifiers::default(),
            phase: Phase::Down,
        }
    }

    /// A key that produces no character, such as backspace.
    #[must_use]
    pub fn key(vk: u32, phase: Phase) -> Self {
        Self {
            vk,
            ch: None,
            modifiers: Modifiers::default(),
            phase,
        }
    }

    /// A side-effect-free "would you handle this?" query.
    ///
    /// TSF calls `OnTestKeyDown` before every real key; the engine must answer
    /// without mutating state, which is why the phase is part of the event
    /// rather than a separate method.
    #[must_use]
    pub fn test(self) -> Self {
        Self {
            phase: Phase::Test,
            ..self
        }
    }
}

/// Modifier state. A struct of booleans rather than a bitflag type: the engine
/// has no need for bit operations, and this keeps `avro-core` dependency-free.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    /// Shift held.
    pub shift: bool,
    /// Control held.
    pub ctrl: bool,
    /// Alt held.
    pub alt: bool,
    /// The Windows key or the macOS Command key.
    pub win: bool,
    /// Caps Lock active.
    pub caps_lock: bool,
}

/// Which phase of a keystroke an event belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// The key was pressed.
    Down,
    /// The key was released.
    Up,
    /// A query that must not change state (TSF `OnTestKeyDown`).
    Test,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_event_carries_only_a_character() {
        let event = KeyEvent::text('ক');
        assert_eq!(event.vk, 0);
        assert_eq!(event.ch, Some('ক'));
        assert_eq!(event.phase, Phase::Down);
        assert_eq!(event.modifiers, Modifiers::default());
    }

    #[test]
    fn a_test_event_changes_only_the_phase() {
        let event = KeyEvent::text('k').test();
        assert_eq!(event.ch, Some('k'));
        assert_eq!(event.phase, Phase::Test);
    }

    #[test]
    fn a_key_event_carries_no_character() {
        let event = KeyEvent::key(0x08, Phase::Down);
        assert_eq!(event.ch, None);
        assert_eq!(event.vk, 0x08);
    }
}
