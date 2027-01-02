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
use unicode_segmentation::UnicodeSegmentation;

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

/// Turns one fixed-layout edit into a hook plan bounded by the text the hook
/// has actually typed into the document for the active word.
///
/// A fixed-layout engine diffs its own word buffer. That buffer is the hook's
/// transient composition: only the characters the hook has injected for the
/// current word may be corrected. `displayed` is exactly that on-screen word,
/// in the hook's own output encoding. The engine's erase is in UTF-16 units,
/// but host text engines such as Adobe Illustrator delete one grapheme cluster
/// per Backspace, so a code-unit count cannot be sent verbatim: a pre-base kar
/// or reph rewrite that cuts inside a cluster would make the host delete the
/// whole cluster and eat committed text. The plan is therefore rebuilt as a
/// grapheme-cluster replacement of the affected tail. The second half of the
/// answer is `true` when the engine asked to erase more units than the
/// transient buffer holds: the caller must drop the word state after applying
/// the clamped plan so a later key can never reach back into text the
/// application already committed.
#[must_use]
pub fn plan_fixed(displayed: &str, edit: &Edit) -> (HookPlan, bool) {
    let available = u32::try_from(displayed.encode_utf16().count()).unwrap_or(u32::MAX);
    let desync = edit.erase > available;
    let clamped_erase = edit.erase.min(available);

    // The word the engine intends to leave on screen, in code units.
    let mut target = displayed.to_string();
    if clamped_erase > 0 {
        let total = target.encode_utf16().count();
        let keep = total.saturating_sub(clamped_erase as usize);
        let mut seen = 0usize;
        let mut cut = 0usize;
        for (index, ch) in target.char_indices() {
            let width = ch.len_utf16();
            if seen + width > keep {
                break;
            }
            seen += width;
            cut = index + ch.len_utf8();
        }
        target.truncate(cut);
    }
    target.push_str(&edit.insert);

    // An append or a host-owned key needs no backspace. A correction is
    // expressed as whole grapheme clusters so a cluster-deleting host removes
    // exactly the affected clusters and re-types their replacement.
    let (backspaces, insert) = if edit.erase == 0 {
        (0, edit.insert.clone())
    } else {
        let before_clusters: Vec<&str> = displayed.graphemes(true).collect();
        let target_clusters: Vec<&str> = target.graphemes(true).collect();
        let mut common = 0usize;
        for (old, new) in before_clusters.iter().zip(target_clusters.iter()) {
            if old == new {
                common += 1;
            } else {
                break;
            }
        }
        let backspaces =
            u32::try_from(before_clusters.len().saturating_sub(common)).unwrap_or(u32::MAX);
        let insert: String = target_clusters[common..].concat();
        (backspaces, insert)
    };

    (
        HookPlan {
            backspaces,
            units: insert.encode_utf16().collect(),
            pass_to_host: !edit.swallow,
        },
        desync,
    )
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

    #[test]
    fn a_fixed_plan_corrects_only_the_uncommitted_word_on_screen() {
        // `বাি` -> `বাষি`: the engine asks for 1 unit, the word holds 3, but
        // the host deletes one cluster, so the whole cluster is replaced.
        let (plan, desync) = plan_fixed("বাি", &Edit::replace(1, "ষি"));
        assert!(!desync);
        assert_eq!(plan.backspaces, 1);
        assert_eq!(plan.units, "বাষি".encode_utf16().collect::<Vec<_>>());
        // `বাষি` -> `বার্ষি`: the engine asks for 2 units; only the trailing
        // cluster is replaced.
        let (plan, desync) = plan_fixed("বাষি", &Edit::replace(2, "র্ষি"));
        assert!(!desync);
        assert_eq!(plan.backspaces, 1);
        assert_eq!(plan.units, "র্ষি".encode_utf16().collect::<Vec<_>>());
    }

    #[test]
    fn a_fixed_plan_never_erases_before_the_word_without_a_buffer() {
        // No on-screen word: the engine's correction cannot belong to the
        // active word, so no backspace may reach committed text.
        let (plan, desync) = plan_fixed("", &Edit::replace(2, "ক"));
        assert!(desync, "the engine lost its transient buffer");
        assert_eq!(plan.backspaces, 0);
        assert_eq!(plan.units, vec![0x0995]);

        // A partial buffer is only erased to its own length.
        let (plan, desync) = plan_fixed("বা", &Edit::replace(5, "ক"));
        assert!(desync);
        assert_eq!(plan.backspaces, 1);
    }

    #[test]
    fn a_fixed_plan_replaces_the_affected_cluster() {
        // The whole on-screen cluster is replaced when the erase cuts into it.
        let (plan, desync) = plan_fixed("বাি", &Edit::replace(3, "ক"));
        assert!(!desync);
        assert_eq!(plan.backspaces, 1);
        assert_eq!(plan.units, "ক".encode_utf16().collect::<Vec<_>>());
    }
}
