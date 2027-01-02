//! Pure policy for TSF inline composition and real-time candidates in fixed
//! keyboard layouts.
//!
//! A fixed layout used to type straight into the document: every keystroke was
//! an immediate replacement applied to the host selection. The TSF shell now
//! keeps the word in an `ITfComposition` when the user enables inline
//! composition, so the host draws the familiar underlined preedit and the
//! candidate card can anchor to the composition range through
//! `ITfContextView::GetTextExt`.
//!
//! Everything that decides *what* should happen to the composition lives here,
//! free of COM and `unsafe`, so the decisions are tested on every target. The
//! Windows module only performs the COM calls those decisions describe.

use avro_config::FixedLayoutsConfig;
use avro_core::Edit;

use crate::plan::{self, CompositionAction, PlanError, RangePlan};

/// The Fixed Layouts settings that shape the TSF inline-composition pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixedTsfOptions {
    /// Keep the in-progress word in a TSF composition while typing.
    pub inline_composition: bool,
    /// Offer dictionary suggestions for the in-progress word.
    pub enable_word_prediction: bool,
    /// Let Space commit the composition and write the trailing space itself.
    pub auto_commit_on_space: bool,
}

impl Default for FixedTsfOptions {
    fn default() -> Self {
        Self {
            inline_composition: true,
            enable_word_prediction: true,
            auto_commit_on_space: true,
        }
    }
}

impl FixedTsfOptions {
    /// Reads the options from the fixed-layout settings record.
    #[must_use]
    pub const fn from_config(config: &FixedLayoutsConfig) -> Self {
        Self {
            inline_composition: config.tsf_inline_composition,
            enable_word_prediction: config.enable_word_prediction,
            auto_commit_on_space: config.auto_commit_on_space,
        }
    }

    /// Whether the inline composition pipeline is active for this session.
    ///
    /// The pipeline works for both output modes. A Unicode session composes
    /// Bengali text directly; an ANSI session composes the layout's legacy
    /// bytes as ordinary UTF-16 text, and the shell skips the Bengali language
    /// property so the host keeps the user's ANSI font instead of switching to
    /// a Unicode Bengali face.
    #[must_use]
    pub const fn inline_active(&self) -> bool {
        self.inline_composition
    }
}

/// Whether fixed-layout output is word content that belongs inside the
/// composition.
///
/// A fixed layout maps some punctuation keys to Bengali kars and hasantas (for
/// example Probhat's brackets type `ে`/`ো`), and those keys must extend the word
/// exactly like a letter. Output that carries a Bengali letter, sign or digit
/// composes; ASCII punctuation, danda and currency signs finish the rule and
/// stay outside the composition.
#[must_use]
pub fn is_word_text(text: &str) -> bool {
    text.chars().any(|ch| {
        let code = ch as u32;
        // The Bengali block, minus its currency and numeric-symbol tail
        // (`৳`, `৴`..`৺`), which punctuation uses instead of words.
        (0x0980..=0x09FF).contains(&code) && !(0x09F2..=0x09FB).contains(&code)
    })
}

/// The plan for one word key inside the fixed-layout inline composition.
///
/// `composition` is the number of UTF-16 units the open composition holds, or
/// `0` when this key starts a new word. The first key therefore produces
/// [`CompositionAction::Start`] and every following one
/// [`CompositionAction::Update`], including Backspace, whose edit erases the
/// removed cluster and ends the composition when the word becomes empty.
///
/// # Errors
///
/// [`PlanError::EraseOutsideComposition`] when the engine asks to erase more
/// units than the open composition shows. The shell treats that as a lost
/// composition and starts over rather than erasing host text.
pub fn word_plan(edit: &Edit, composition: u32) -> Result<RangePlan, PlanError> {
    plan::plan(edit, composition)
}

/// The plan that finishes an open composition and appends the punctuation (or
/// symbol) the user typed, in the same edit session.
///
/// With no open composition the punctuation is written in a short transient
/// composition, so Word keeps it in the Bengali run's font slot, and the
/// composition ends before the key handler returns. Either way the fixed word
/// buffer is cleared by the caller.
#[must_use]
pub fn punctuation_plan(text: &str, composition: u32) -> RangePlan {
    if composition > 0 {
        RangePlan {
            erase: 0,
            insert: text.to_owned(),
            composition: CompositionAction::End,
            pass_to_host: false,
            anchor: false,
        }
    } else {
        RangePlan {
            erase: 0,
            insert: text.to_owned(),
            composition: CompositionAction::Transient,
            pass_to_host: false,
            anchor: true,
        }
    }
}

/// What the shell does with the Space key while a fixed-layout composition is
/// open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceAction {
    /// Commit the word and the space in one edit and consume the key.
    Commit(RangePlan),
    /// End the composition and let the host insert its own space (the key
    /// sink answers FALSE so the host applies the key itself).
    EndAndPass,
}

/// The Space decision for an open fixed-layout composition.
///
/// Space always finalizes the composition. With `auto_commit_on_space` on, the
/// word and the space are written by the shell in one edit so the host cannot
/// insert the space in front of the committed word; with it off, the
/// composition ends and the host applies its own space afterwards.
#[must_use]
pub fn space_action(auto_commit_on_space: bool, composition: u32) -> SpaceAction {
    if auto_commit_on_space && composition > 0 {
        SpaceAction::Commit(RangePlan {
            erase: 0,
            insert: String::from(" "),
            composition: CompositionAction::End,
            pass_to_host: false,
            anchor: false,
        })
    } else {
        SpaceAction::EndAndPass
    }
}

/// The plan that replaces the open composition with a chosen candidate row.
///
/// `erase` is the number of UTF-16 units the composition currently shows;
/// `insert` is the chosen word already rendered for the session's output mode,
/// plus any suffix (Space writes its own trailing space in the same edit).
#[must_use]
pub fn candidate_commit_plan(erase: u32, insert: String) -> RangePlan {
    RangePlan {
        erase,
        insert,
        composition: CompositionAction::Commit,
        pass_to_host: false,
        anchor: false,
    }
}

/// The plan that ends an open composition while keeping its visible text as
/// committed document text.
#[must_use]
pub fn end_plan() -> RangePlan {
    RangePlan {
        erase: 0,
        insert: String::new(),
        composition: CompositionAction::End,
        pass_to_host: false,
        anchor: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_enable_the_whole_pipeline() {
        let options = FixedTsfOptions::default();
        assert!(options.inline_composition);
        assert!(options.enable_word_prediction);
        assert!(options.auto_commit_on_space);
        assert!(options.inline_active());
        assert_eq!(
            FixedTsfOptions::from_config(&FixedLayoutsConfig::default()),
            options
        );
    }

    #[test]
    fn bengali_word_output_composes_but_punctuation_does_not() {
        for word in ["ক", "ে", "্", "ৎ", "আম", "১"] {
            assert!(is_word_text(word), "{word:?} is word content");
        }
        for punctuation in ["", ".", ";", "!", "।", "৳", " ", "abc"] {
            assert!(!is_word_text(punctuation), "{punctuation:?} ends the word");
        }
    }

    #[test]
    fn the_first_word_key_starts_a_composition_and_the_next_updates_it() {
        let start = word_plan(&Edit::append("আ"), 0).expect("a valid plan");
        assert_eq!(start.composition, CompositionAction::Start);
        assert_eq!(start.insert, "আ");

        let update = word_plan(&Edit::append("ম"), 1).expect("a valid plan");
        assert_eq!(update.composition, CompositionAction::Update);
        assert_eq!(update.insert, "ম");
    }

    #[test]
    fn a_backspace_edit_stays_inside_the_composition() {
        let plan = word_plan(&Edit::replace(1, ""), 2).expect("a valid plan");
        assert_eq!(plan.composition, CompositionAction::Update);
        assert_eq!(plan.erase, 1);
        assert!(plan.insert.is_empty());
    }

    #[test]
    fn punctuation_finishes_an_open_composition_in_the_same_edit() {
        let plan = punctuation_plan("।", 3);
        assert_eq!(plan.composition, CompositionAction::End);
        assert_eq!(plan.erase, 0);
        assert_eq!(plan.insert, "।");
        assert!(!plan.pass_to_host);

        let standalone = punctuation_plan(".", 0);
        assert_eq!(standalone.composition, CompositionAction::Transient);
        assert_eq!(standalone.insert, ".");
    }

    #[test]
    fn space_commits_the_composition_when_auto_commit_is_on() {
        let SpaceAction::Commit(plan) = space_action(true, 2) else {
            panic!("Space must commit the composition");
        };
        assert_eq!(plan.composition, CompositionAction::End);
        assert_eq!(plan.insert, " ");
        assert_eq!(plan.erase, 0);
        assert!(!plan.pass_to_host);

        assert_eq!(space_action(false, 2), SpaceAction::EndAndPass);
        assert_eq!(space_action(true, 0), SpaceAction::EndAndPass);
    }

    #[test]
    fn a_candidate_commit_replaces_the_whole_composition() {
        let plan = candidate_commit_plan(2, String::from("আমার"));
        assert_eq!(plan.composition, CompositionAction::Commit);
        assert_eq!(plan.erase, 2);
        assert_eq!(plan.insert, "আমার");
        assert!(!plan.pass_to_host);
    }
}
