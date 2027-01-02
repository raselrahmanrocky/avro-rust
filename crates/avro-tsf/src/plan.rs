//! The pure half of applying an [`Edit`] to a TSF range (plan WP-07 step 5).
//!
//! TSF changes text through ranges, not through character events. To apply an
//! edit the shell collapses a range over the units being replaced, calls
//! `SetText` with the new text, and starts, updates or ends the composition
//! according to what the engine asked for. [`plan`] decides all of that from
//! the edit and the composition length; the shell keeps the COM pointers.
//!
//! The one rule that must not be re-derived here is the erase count:
//! [`Edit::erase`] is already in **UTF-16 code units**, which is exactly TSF's
//! unit, so the plan copies it and never recomputes it from the insert.
//!
//! A plan that would erase past an open composition is an error rather than a
//! silent clamp. The contract says the engine's erases are within the
//! composition; letting the range reach past it would delete text the user
//! already committed, which is worse than a visible failure. A fixed layout
//! uses the same composition plans when its TSF inline composition is enabled;
//! its direct, composition-free edit (inline composition disabled or ANSI
//! output) is planned by [`plan_fixed`] and applied by the shell to the
//! selection range.

use std::fmt;

use avro_core::Edit;

/// What the shell should do with the composition around this edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompositionAction {
    /// Leave the composition as it is (there is none, or nothing changes).
    None,
    /// Start a composition over the inserted text.
    Start,
    /// Insert text in a short composition and end it in the same edit session.
    ///
    /// Standalone punctuation and symbols use this so the insertion shares a
    /// tagged composition range with nearby Bengali text and keeps the Complex
    /// Script font slot, without leaving an open composition behind.
    Transient,
    /// The edit updates the composition already open.
    Update,
    /// The composition ends after the edit; the text stays on screen.
    End,
    /// The edit replaces the units it erases with its text and then ends the
    /// composition, in the same session.
    ///
    /// This is a candidate commit: the word the document shows and the key
    /// that chose the row reach the host as one edit, so the host can never
    /// process the end of the composition before the replacement and leave its
    /// caret at the composition start.
    Commit,
    /// Remove the visible composition text and end the composition.
    Clear,
}

/// Everything a TSF shell needs for one [`Edit`], with no COM types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangePlan {
    /// UTF-16 units to replace before the caret, copied from the edit.
    pub erase: u32,
    /// The text to set after the erase, in logical order.
    pub insert: String,
    /// What to do with the composition.
    pub composition: CompositionAction,
    /// Whether the host must also process the key (`!edit.swallow`).
    pub pass_to_host: bool,
    /// Whether a new composition should include the nearest preceding non-ASCII
    /// host text so a format-neutral symbol keeps the Bengali run's font slot.
    pub anchor: bool,
}

impl RangePlan {
    /// Whether the plan changes the document, even when it inserts nothing.
    ///
    /// A delete-only edit is still a replacement: the shell must apply an
    /// empty string to the erased range. Skipping that write leaves the
    /// document text in place while the engine and composition length move
    /// forward, which makes later Backspace and typing disagree with what the
    /// user can see.
    #[must_use]
    pub fn replaces_text(&self) -> bool {
        self.erase > 0 || !self.insert.is_empty()
    }
}

/// Why an edit cannot be expressed as a range plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    /// The edit erases more units than the composition holds.
    EraseOutsideComposition {
        /// Units the edit asked to erase.
        erase: u32,
        /// Units the composition actually holds.
        composition: u32,
    },
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EraseOutsideComposition { erase, composition } => write!(
                f,
                "edit erases {erase} UTF-16 units but the composition holds {composition}"
            ),
        }
    }
}

impl std::error::Error for PlanError {}

/// Turns one edit and the current composition length into a range plan.
///
/// `composition` is the number of UTF-16 units the open composition holds, or
/// `0` when there is none. With an open composition the returned
/// [`RangePlan::erase`] is never larger than it; with `0` a fixed layout's
/// erase-before-caret edit is allowed and the shell applies it through the
/// selection range.
///
/// The composition action follows the edit's two flags:
///
/// * `commit` ends the composition, whether or not this edit also inserts text
///   (space and punctuation commit the word they append).
/// * `composing` keeps one open. It starts one only when there is text to show;
///   a swallowed key with no text and no composition is eaten without opening
///   an empty composition.
/// * neither flag means the engine is done with the composition, so an open one
///   ends while the key itself goes on to the host ([`RangePlan::pass_to_host`]).
pub fn plan(edit: &Edit, composition: u32) -> Result<RangePlan, PlanError> {
    if composition > 0 && edit.erase > composition {
        return Err(PlanError::EraseOutsideComposition {
            erase: edit.erase,
            composition,
        });
    }

    let composition = if edit.commit {
        CompositionAction::End
    } else if !edit.composing {
        if composition > 0 {
            CompositionAction::End
        } else {
            CompositionAction::None
        }
    } else if composition > 0 {
        CompositionAction::Update
    } else if edit.insert.is_empty() {
        // `Edit::swallow()`: the key is consumed, but there is nothing to put
        // in a composition, so do not start an empty one.
        CompositionAction::None
    } else {
        CompositionAction::Start
    };

    Ok(RangePlan {
        erase: edit.erase,
        insert: edit.insert.clone(),
        composition,
        pass_to_host: !edit.swallow,
        anchor: false,
    })
}

/// Turns a fixed layout edit into a range plan with no composition at all.
///
/// This is the direct path used when a fixed layout's TSF inline composition is
/// disabled or the output is ANSI: the layout types straight into the document,
/// with immediate insertions and stateful replacements (`erase` units before
/// the caret, then `insert`). The shell applies them to the selection range
/// with `ITfRange::ShiftStart`, falling back to the host when the range refuses
/// to move back. The erase is not bounded by a composition because this path
/// keeps none.
#[must_use]
pub fn plan_fixed(edit: &Edit) -> RangePlan {
    RangePlan {
        erase: edit.erase,
        insert: edit.insert.clone(),
        composition: CompositionAction::None,
        pass_to_host: !edit.swallow,
        anchor: false,
    }
}

/// Makes a plan that removes the whole visible composition.
///
/// The erase count is copied from the shell's tracked UTF-16 composition
/// length so the replacement cannot reach into host-owned text. The explicit
/// `Clear` action makes the intent different from an ordinary composition
/// update: the visible text is erased and the composition ends.
#[must_use]
pub fn clear(composition: u32) -> RangePlan {
    RangePlan {
        erase: composition,
        insert: String::new(),
        composition: CompositionAction::Clear,
        pass_to_host: false,
        anchor: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_text_starts_a_composition() {
        let edit = Edit::append("ক");
        let plan = plan(&edit, 0).expect("the plan is valid");
        assert_eq!(plan.erase, 0);
        assert_eq!(plan.insert, "ক");
        assert_eq!(plan.composition, CompositionAction::Start);
        assert!(!plan.pass_to_host);
    }

    #[test]
    fn more_text_updates_the_composition() {
        let edit = Edit::append("ো");
        let plan = plan(&edit, 1).expect("the plan is valid");
        assert_eq!(plan.composition, CompositionAction::Update);
    }

    #[test]
    fn a_commit_ends_the_composition() {
        let edit = Edit::append(" ").committing();
        let plan = plan(&edit, 2).expect("the plan is valid");
        assert_eq!(plan.composition, CompositionAction::End);
        assert!(!plan.pass_to_host);
    }

    #[test]
    fn a_noop_ends_an_open_composition_but_lets_the_key_through() {
        let plan = plan(&Edit::noop(), 3).expect("the plan is valid");
        assert_eq!(plan.composition, CompositionAction::End);
        assert!(plan.pass_to_host);
    }

    #[test]
    fn a_noop_without_a_composition_does_nothing() {
        let plan = plan(&Edit::noop(), 0).expect("the plan is valid");
        assert_eq!(plan.composition, CompositionAction::None);
        assert!(plan.pass_to_host);
    }

    #[test]
    fn a_swallowed_key_without_text_does_not_open_a_composition() {
        let plan = plan(&Edit::swallow(), 0).expect("the plan is valid");
        assert_eq!(plan.composition, CompositionAction::None);
        assert!(!plan.pass_to_host);
    }

    #[test]
    fn a_delete_only_plan_still_replaces_text() {
        let plan = plan(&Edit::replace(1, ""), 1).expect("the plan is valid");
        assert_eq!(plan.erase, 1);
        assert!(plan.insert.is_empty());
        assert!(plan.replaces_text());
        assert_eq!(plan.composition, CompositionAction::Update);
    }

    #[test]
    fn erase_is_utf16_units_not_characters() {
        // `😀` is two UTF-16 units. A plan that counted characters would say 1.
        let edit = Edit::replace(2, "ক");
        let result = plan(&edit, 2).expect("the plan is valid");
        assert_eq!(result.erase, 2);

        let beyond = plan(&edit, 1).expect_err("the emoji needs two units");
        assert_eq!(
            beyond,
            PlanError::EraseOutsideComposition {
                erase: 2,
                composition: 1
            },
        );
    }

    #[test]
    fn a_passing_commit_ends_the_composition_and_still_passes_the_key() {
        let edit = Edit::append("").committing().passing();
        let plan = plan(&edit, 1).expect("the plan is valid");
        assert_eq!(plan.composition, CompositionAction::End);
        assert!(plan.pass_to_host);
    }

    #[test]
    fn a_swallow_inside_a_composition_only_updates_it() {
        let plan = plan(&Edit::swallow(), 2).expect("the plan is valid");
        assert_eq!(plan.composition, CompositionAction::Update);
        assert!(!plan.pass_to_host);
    }

    #[test]
    fn clearing_a_composition_erases_its_visible_range() {
        let plan = clear(3);
        assert_eq!(plan.erase, 3);
        assert!(plan.insert.is_empty());
        assert_eq!(plan.composition, CompositionAction::Clear);
        assert!(!plan.pass_to_host);
    }

    #[test]
    fn the_error_explains_the_two_counts() {
        let error = plan(&Edit::replace(3, ""), 1).expect_err("the plan is invalid");
        assert_eq!(
            error.to_string(),
            "edit erases 3 UTF-16 units but the composition holds 1"
        );
    }

    #[test]
    fn a_fixed_layout_edit_replaces_before_the_caret_without_a_composition() {
        // No composition: the erase reaches into host text, which the TSF
        // shell does with GetSelection + ShiftStart instead of a composition.
        let plan = plan_fixed(&Edit::replace(3, "ক"));
        assert_eq!(plan.erase, 3);
        assert_eq!(plan.insert, "ক");
        assert_eq!(plan.composition, CompositionAction::None);
        assert!(!plan.pass_to_host);
        assert!(plan.replaces_text());
    }

    #[test]
    fn a_fixed_layout_swallowed_noop_consumes_the_key_without_text() {
        let plan = plan_fixed(&Edit::swallow());
        assert_eq!(plan.erase, 0);
        assert!(plan.insert.is_empty());
        assert_eq!(plan.composition, CompositionAction::None);
        assert!(!plan.pass_to_host);
        assert!(!plan.replaces_text());
    }

    #[test]
    fn a_fixed_layout_noop_passes_the_key_to_the_host() {
        let plan = plan_fixed(&Edit::noop());
        assert_eq!(plan.composition, CompositionAction::None);
        assert!(plan.pass_to_host);
    }
}
