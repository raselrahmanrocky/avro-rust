//! Pure half of applying an engine [`Edit`] through the low-level hook.
//!
//! The hook has no TSF range API. It reproduces an edit by injecting
//! `WH_KEYBOARD_LL` events with `SendInput`: one `VK_BACK` down/up pair for
//! every UTF-16 unit to erase, followed by `KEYEVENTF_UNICODE` down/up pairs
//! for every UTF-16 code unit of the inserted text. The encoder here is pure
//! so the exact command sequence is tested without touching the keyboard.
//!
//! The erase count is copied from [`Edit::erase`], which is already in UTF-16
//! code units, and the insert is encoded with `encode_utf16` so surrogate
//! pairs become the two units Windows expects.

use avro_core::Edit;

/// The virtual-key code for Backspace.
pub const VK_BACK: u16 = 0x08;

/// One synthetic `SendInput` event in the form the hook needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// `VK_BACK` key down.
    BackspaceDown,
    /// `VK_BACK` key up.
    BackspaceUp,
    /// A UTF-16 code unit typed as a Unicode key down.
    UnicodeDown(u16),
    /// The matching Unicode key up.
    UnicodeUp(u16),
}

/// The hook's translation of one engine edit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HookPlan {
    /// Backspaces to inject before the text, copied from the edit's erase.
    pub backspaces: u32,
    /// UTF-16 code units to inject as Unicode text, in order.
    pub units: Vec<u16>,
    /// Whether the original key still belongs to the host (`!edit.swallow`).
    pub pass_to_host: bool,
}

impl HookPlan {
    /// Whether the plan changes the document, even with an empty insert.
    ///
    /// A delete-only edit still has to inject its backspaces; skipping them
    /// would leave the document text in place while the engine moved on.
    #[must_use]
    pub fn replaces_text(&self) -> bool {
        self.backspaces > 0 || !self.units.is_empty()
    }

    /// The ordered `SendInput` sequence for this plan.
    ///
    /// Every backspace is a down/up pair and every text unit is a down/up
    /// pair, so the host receives complete keystrokes in logical order.
    #[must_use]
    pub fn commands(&self) -> Vec<Command> {
        let mut commands =
            Vec::with_capacity((self.backspaces as usize) * 2 + self.units.len().saturating_mul(2));
        for _ in 0..self.backspaces {
            commands.push(Command::BackspaceDown);
            commands.push(Command::BackspaceUp);
        }
        for &unit in &self.units {
            commands.push(Command::UnicodeDown(unit));
            commands.push(Command::UnicodeUp(unit));
        }
        commands
    }
}

/// Turns one engine edit into the hook's injected command plan.
#[must_use]
pub fn plan(edit: &Edit) -> HookPlan {
    HookPlan {
        backspaces: edit.erase,
        units: edit.insert.encode_utf16().collect(),
        pass_to_host: !edit.swallow,
    }
}

/// The hook composes the edit's erase and insert in the same order TSF does,
/// so a stateful replacement (erase 1, insert `ক`) injects Backspace then `ক`
/// exactly like the range planner's `ShiftStart` then `SetText`.
#[cfg(test)]
mod tests {
    use super::*;

    fn flat(commands: &[Command]) -> &[Command] {
        commands
    }

    #[test]
    fn a_plain_character_is_one_unicode_down_up_pair() {
        let plan = plan(&Edit::append("ক"));
        assert_eq!(plan.backspaces, 0);
        assert_eq!(plan.units, vec![0x0995]);
        assert!(!plan.pass_to_host);
        assert!(plan.replaces_text());
        assert_eq!(
            flat(&plan.commands()),
            [Command::UnicodeDown(0x0995), Command::UnicodeUp(0x0995)]
        );
    }

    #[test]
    fn a_stateful_replacement_backspaces_then_types() {
        let plan = plan(&Edit::replace(1, "ক"));
        assert_eq!(plan.backspaces, 1);
        assert_eq!(plan.units, vec![0x0995]);
        assert_eq!(
            plan.commands(),
            [
                Command::BackspaceDown,
                Command::BackspaceUp,
                Command::UnicodeDown(0x0995),
                Command::UnicodeUp(0x0995),
            ]
        );
    }

    #[test]
    fn a_delete_only_edit_still_injects_backspaces() {
        let plan = plan(&Edit::replace(2, ""));
        assert_eq!(plan.backspaces, 2);
        assert!(plan.units.is_empty());
        assert!(plan.replaces_text());
        assert_eq!(
            plan.commands(),
            [
                Command::BackspaceDown,
                Command::BackspaceUp,
                Command::BackspaceDown,
                Command::BackspaceUp,
            ]
        );
    }

    #[test]
    fn a_noop_plan_has_no_commands_and_passes_the_key() {
        let plan = plan(&Edit::noop());
        assert!(!plan.replaces_text());
        assert!(plan.commands().is_empty());
        assert!(plan.pass_to_host);
    }

    #[test]
    fn a_swallowed_noop_consumes_the_key_without_text() {
        let plan = plan(&Edit::swallow());
        assert!(!plan.replaces_text());
        assert!(plan.commands().is_empty());
        assert!(!plan.pass_to_host);
    }

    #[test]
    fn a_passing_commit_still_passes_its_key_after_typing() {
        let plan = plan(&Edit::append(" ").committing().passing());
        assert_eq!(plan.units, vec![0x0020]);
        assert!(plan.pass_to_host);
    }

    #[test]
    fn an_astral_character_becomes_two_utf16_units() {
        // `😀` is U+1F600, encoded as the surrogate pair D83D DE00.
        let plan = plan(&Edit::append("😀"));
        assert_eq!(plan.units, vec![0xD83D, 0xDE00]);
        assert_eq!(plan.commands().len(), 4);
        assert_eq!(plan.commands()[0], Command::UnicodeDown(0xD83D),);
        assert_eq!(plan.commands()[2], Command::UnicodeDown(0xDE00),);
    }

    #[test]
    fn the_erase_count_is_copied_in_utf16_units() {
        // The engine counts UTF-16 units, not characters: a plan must not
        // recompute the erase from the inserted text.
        let edit = Edit::replace(2, "ক");
        let plan = plan(&edit);
        assert_eq!(plan.backspaces, 2);
    }
}
