//! The platform-neutral Avro engine.
//!
//! One engine, three shells (plan §0): `avro-core` owns every language
//! behaviour and nothing else. It has no OS dependency, no async runtime and no
//! I/O crate, and it is `#![forbid(unsafe_code)]` (plan §3.2).
//!
//! The boundary is two types, and everything downstream is judged against it:
//!
//! ```text
//! shell ── KeyEvent ──▶ avro-core ── Edit ──▶ shell
//! ```
//!
//! Two design rules from the plan are load-bearing and are repeated in
//! [`Edit`]: `erase` counts **UTF-16 code units**, and the core never asks a
//! shell to press backspace — it asks it to replace a range.
//!
//! [`StubEngine`] is the Phase 0 shape of the state machine: it returns
//! [`Edit::noop`]. Two real engines sit beside it, one per typing style
//! (`docs/DECISIONS.md` R-D16): [`ModernEngine`] (work package 1.3) appends and
//! rewrites the tail — conjuncts, kars, reph, hasanta, word boundaries — and
//! [`OldEngine`] (work package 1.4) holds pre-base kars in memory until their
//! consonant arrives and pops them one press at a time. Both report one [`Edit`]
//! per key and share the window, the settings and the diff rule in `typing`.
//!
//! A shell holds [`Session`], not an engine: it routes a layout to the engine
//! `dispatch` picks, replays the settings and the mode onto it, and answers
//! nothing at all while [`KeyboardMode::SysDefault`](dispatch::KeyboardMode) is
//! active. `docs/PARITY.md` lists the behaviours the corpus proves, and the few
//! that are still open.
//!
//! [`chars`] holds the ported Bengali character table (work package 1.1). It is
//! data and four predicates, and the first thing the engine will consult.
//! [`dispatch`] holds the layout routing of `clsLayout` (work package 1.2):
//! which engine a layout id selects, and the on/off mode the user toggles.

#![forbid(unsafe_code)]

pub mod chars;
pub mod dispatch;
mod edit;
mod engine;
mod key;
pub mod learned;
mod modern;
mod old;
mod phonetic_engine;
mod session;
pub mod settings;
mod state;
mod studio_fixed;
mod studio_phonetic;
pub mod suggestion;
mod typing;
pub mod window_state;

pub use avro_layout::{LayoutError, LayoutId, TypingStyle};
// The engine's dependency graph (plan §3.2) is part of its public surface, so
// the crates it is built on are reachable from here rather than being hidden
// behind a module list that only grows when behaviour does.
pub use avro_ansi as ansi;
pub use avro_dict as dict;
pub use avro_layout as layout;
pub use avro_phonetic as phonetic;
pub use edit::Edit;
pub use engine::{Engine, StubEngine};
pub use key::{KeyEvent, Modifiers, Phase};
pub use learned::LearnedWords;
pub use modern::ModernEngine;
pub use old::OldEngine;
pub use phonetic_engine::PhoneticEngine;
pub use session::Session;
pub use settings::{EngineSettings, PhoneticSettings, SettingsError, SuggestionMode};
pub use state::{DeadKey, KarState, State};
pub use studio_fixed::StudioFixedEngine;
pub use studio_phonetic::StudioPhoneticTranslator;
pub use suggestion::{Candidate, Origin, Suggestion, SuggestionOptions};
pub use typing::{AnsiMapping, TRACK_LEN, TypingSettings};
pub use window_state::{WindowKeyboardState, WindowStateManager};

/// How committed text is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputMode {
    /// Logical-order Unicode Bengali. The default, and the only mode v1
    /// reaches from a shell (plan §6.7, `docs/DECISIONS.md` R-D3).
    #[default]
    Unicode,
    /// Legacy visual-order ANSI/Bijoy, meaningful only with a legacy font.
    Ansi,
}

impl OutputMode {
    /// The spelling used in corpus and settings files.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unicode => "unicode",
            Self::Ansi => "ansi",
        }
    }

    /// Parses the spelling used in corpus and settings files.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "unicode" => Some(Self::Unicode),
            "ansi" => Some(Self::Ansi),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_modes_round_trip_through_their_wire_spelling() {
        for mode in [OutputMode::Unicode, OutputMode::Ansi] {
            assert_eq!(OutputMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(OutputMode::parse("bijoy"), None);
        assert_eq!(OutputMode::default(), OutputMode::Unicode);
    }

    #[test]
    fn the_engine_boundary_is_reachable_from_the_crate_root() {
        let mut engine: Box<dyn Engine> = Box::new(StubEngine::new());
        let edit = engine.key(KeyEvent::text('k').test());
        assert!(edit.is_noop());
        assert_eq!(engine.set_layout(LayoutId::from("avro-probhat")), Ok(()));
    }
}
