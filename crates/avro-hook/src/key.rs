//! Pure translation of a Windows low-level keyboard hook observation.
//!
//! `WH_KEYBOARD_LL` reports a `KBDLLHOOKSTRUCT` with the virtual key, scan
//! code, flags and the caller's `dwExtraInfo`. The runtime cannot know which of
//! those observations are its own synthetic keystrokes without this module:
//! every event this hook injects carries [`INJECTED_TAG`] in `dwExtraInfo`, and
//! Windows also marks every synthetic event with `LLKHF_INJECTED`. Both are
//! ignored so an injected Backspace or Unicode unit can never feed back into
//! the hook and type forever.

use avro_core::{KeyEvent, Modifiers, Phase};

/// `LLKHF_EXTENDED`: the key is an extended key such as Right Ctrl or arrows.
pub const FLAG_EXTENDED: u32 = 0x01;
/// `LLKHF_LOWER_IL_INJECTED`: injected by a lower-integrity process.
pub const FLAG_LOWER_IL_INJECTED: u32 = 0x02;
/// `LLKHF_INJECTED`: injected by `SendInput` or a similar API.
pub const FLAG_INJECTED: u32 = 0x10;
/// `LLKHF_ALTERED`: the event was altered by another hook.
pub const FLAG_ALTERED: u32 = 0x20;
/// `LLKHF_UP`: the key was released.
pub const FLAG_UP: u32 = 0x80;

/// The extra-info value stamped on every event this hook injects.
///
/// The four bytes spell `AVRO`; any colliding event is treated as ours and
/// ignored, which is safer than feeding it back through the engine.
pub const INJECTED_TAG: usize = 0x4F52_5641;

/// A `KBDLLHOOKSTRUCT` reduced to the fields the hook needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HookKey {
    /// `vkCode`
    pub vk: u32,
    /// `scanCode`
    pub scan: u32,
    /// `flags`
    pub flags: u32,
    /// `dwExtraInfo`
    pub extra_info: usize,
}

impl HookKey {
    /// Whether Windows marked the event as synthetic (`LLKHF_INJECTED` or the
    /// lower-integrity variant).
    #[must_use]
    pub fn is_injected(&self) -> bool {
        self.flags & (FLAG_INJECTED | FLAG_LOWER_IL_INJECTED) != 0
    }

    /// Whether the event carries this hook's own injection tag.
    #[must_use]
    pub fn is_ours(&self) -> bool {
        self.extra_info == INJECTED_TAG
    }

    /// Whether the hook must ignore the event entirely.
    ///
    /// Both synthetic flags and our tag are ignored: Windows sets
    /// `LLKHF_INJECTED` on `SendInput` output, and the tag also catches an
    /// event whose flags were dropped by another hook.
    #[must_use]
    pub fn should_ignore(&self) -> bool {
        self.is_injected() || self.is_ours()
    }

    /// Whether this is a key-release event (`LLKHF_UP`).
    #[must_use]
    pub fn is_key_up(&self) -> bool {
        self.flags & FLAG_UP != 0
    }

    /// Whether the key is an extended key.
    #[must_use]
    pub fn is_extended(&self) -> bool {
        self.flags & FLAG_EXTENDED != 0
    }

    /// The engine phase for this observation.
    #[must_use]
    pub fn phase(&self) -> Phase {
        if self.is_key_up() {
            Phase::Up
        } else {
            Phase::Down
        }
    }
}

/// The character the engine should see for a key.
///
/// Control characters (`\r`, `\u{8}`, Tab, …) are dropped: those keys reach the
/// engine through their virtual key, and a control character must never enter
/// the phonetic buffer.
#[must_use]
pub fn character(produced: Option<char>) -> Option<char> {
    produced.filter(|ch| !ch.is_control())
}

/// Normalises one hook observation into an engine event.
#[must_use]
pub fn event(key: HookKey, produced: Option<char>, modifiers: Modifiers) -> KeyEvent {
    KeyEvent {
        vk: key.vk,
        ch: character(produced),
        modifiers,
        phase: key.phase(),
    }
}

/// The modifier state the hook reads from `GetKeyboardState`.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_injected_event_is_ignored() {
        let key = HookKey {
            vk: 0x08,
            flags: FLAG_INJECTED,
            ..HookKey::default()
        };
        assert!(key.is_injected());
        assert!(key.should_ignore());
    }

    #[test]
    fn a_lower_integrity_injected_event_is_ignored() {
        let key = HookKey {
            vk: 0x41,
            flags: FLAG_LOWER_IL_INJECTED,
            ..HookKey::default()
        };
        assert!(key.should_ignore());
    }

    #[test]
    fn our_own_tag_is_ignored_even_without_the_flag() {
        let key = HookKey {
            vk: 0x08,
            scan: 0,
            flags: 0,
            extra_info: INJECTED_TAG,
        };
        assert!(key.should_ignore());
    }

    #[test]
    fn a_hardware_key_is_not_ignored() {
        let key = HookKey {
            vk: 0x4B,
            scan: 0x25,
            flags: 0,
            extra_info: 0,
        };
        assert!(!key.should_ignore());
        assert!(!key.is_injected());
        assert!(!key.is_ours());
        assert!(!key.is_key_up());
        assert_eq!(key.phase(), Phase::Down);
    }

    #[test]
    fn the_up_flag_selects_the_up_phase() {
        let key = HookKey {
            vk: 0x4B,
            flags: FLAG_UP,
            ..HookKey::default()
        };
        assert!(key.is_key_up());
        assert_eq!(key.phase(), Phase::Up);
    }

    #[test]
    fn extended_keys_keep_their_flag() {
        let key = HookKey {
            vk: 0x2E,
            flags: FLAG_EXTENDED,
            ..HookKey::default()
        };
        assert!(key.is_extended());
        assert!(!key.should_ignore());
    }

    #[test]
    fn control_characters_are_not_text() {
        assert_eq!(character(Some('\u{8}')), None);
        assert_eq!(character(Some('\r')), None);
        assert_eq!(character(Some(' ')), Some(' '));
        assert_eq!(character(Some('k')), Some('k'));
        assert_eq!(character(None), None);
    }

    #[test]
    fn the_event_carries_the_virtual_key_and_modifiers() {
        let key = HookKey {
            vk: 0x41,
            flags: 0,
            ..HookKey::default()
        };
        let modifiers = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let event = event(key, Some('A'), modifiers);
        assert_eq!(event.vk, 0x41);
        assert_eq!(event.ch, Some('A'));
        assert_eq!(event.phase, Phase::Down);
        assert!(event.modifiers.shift);
    }

    #[test]
    fn a_control_character_is_dropped_from_the_event() {
        let key = HookKey {
            vk: 0x0D,
            ..HookKey::default()
        };
        let event = event(key, Some('\r'), Modifiers::default());
        assert_eq!(event.ch, None);
        assert_eq!(event.vk, 0x0D);
    }
}
