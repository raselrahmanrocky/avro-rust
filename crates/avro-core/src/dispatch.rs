//! The layout dispatcher, ported from `clsLayout.pas` (work package 1.2).
//!
//! `TLayout` is not a layout: it holds the three engines and decides which one
//! a keystroke goes to, plus the on/off mode the user toggles. Those two
//! decisions are all that is portable — the rest of the unit is the Windows
//! keyboard hook, `Application.MessageBox` and the settings registry, which
//! belong to a shell and not to the engine.
//!
//! The rule, exactly as the Pascal writes it:
//!
//! ```text
//! layout id is "avrophonetic*"          -> phonetic engine
//! otherwise, FullOldStyleTyping = YES   -> fixed layout, old style
//! otherwise                             -> fixed layout, modern style
//! ```

use avro_layout::{Layout, LayoutId, StudioEngine, TypingStyle};

/// The layout id the Delphi app treats as the phonetic engine.
///
/// It is a literal with a trailing `*` in `clsLayout.Create`, compared
/// case-insensitively — so `AvroPhonetic*` and `avrophonetic*` are the same
/// layout, and a layout genuinely named `avrophonetic` (no star) is not.
pub const PHONETIC_LAYOUT_ID: &str = "avrophonetic*";

/// Which engine handles the active layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineRoute {
    /// The phonetic engine: a grammar over the typed sequence.
    Phonetic,
    /// A fixed layout, in one of its two typing styles.
    Fixed {
        /// The style the fixed layout is typed in.
        style: TypingStyle,
    },
    /// A studio-built fixed layout with its own sequence and regex rules.
    StudioFixed,
}

/// Routes a layout id the way `TLayout.ProcessVKeyDown` does.
///
/// `full_old_style` is the `FullOldStyleTyping` setting, which the Delphi code
/// reads from the registry for every keystroke; a shell reads it once and
/// passes it here, so this function stays free of I/O.
#[must_use]
pub fn route(layout: &LayoutId, full_old_style: bool) -> EngineRoute {
    if layout.as_str().eq_ignore_ascii_case(PHONETIC_LAYOUT_ID) {
        return EngineRoute::Phonetic;
    }
    EngineRoute::Fixed {
        style: if full_old_style {
            TypingStyle::Old
        } else {
            TypingStyle::Modern
        },
    }
}

/// Routes a parsed layout, honouring studio metadata before the legacy id rule.
#[must_use]
pub fn route_layout(layout: &Layout, full_old_style: bool) -> EngineRoute {
    match layout.studio_engine() {
        Some(StudioEngine::Phonetic) => EngineRoute::Phonetic,
        Some(StudioEngine::Fixed) => EngineRoute::StudioFixed,
        None => route(&layout.id, full_old_style),
    }
}

/// The engine on/off mode. Pascal: `enumMode = (SysDefault, Bangla)`.
///
/// This is *not* [`crate::OutputMode`]: that one chooses Unicode versus ANSI
/// output, this one decides whether the engine produces Bengali at all. The
/// names are kept apart on purpose — the Delphi enum is called `enumMode` and
/// is easy to confuse with the output mode when reading the sources.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyboardMode {
    /// The host's own input: the engine passes keys through.
    #[default]
    SysDefault,
    /// Bengali input through the active layout.
    Bangla,
}

impl KeyboardMode {
    /// The other mode. Pascal: `TLayout.ToggleMode`.
    #[must_use]
    pub const fn toggled(self) -> Self {
        match self {
            Self::SysDefault => Self::Bangla,
            Self::Bangla => Self::SysDefault,
        }
    }

    /// Whether the engine produces output in this mode.
    #[must_use]
    pub const fn is_bangla(self) -> bool {
        matches!(self, Self::Bangla)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phonetic_id_is_matched_case_insensitively() {
        for id in ["avrophonetic*", "AvroPhonetic*", "AVROPHONETIC*"] {
            assert_eq!(
                route(&LayoutId::from(id), false),
                EngineRoute::Phonetic,
                "{id} should route to the phonetic engine",
            );
        }
    }

    #[test]
    fn the_star_is_part_of_the_phonetic_id() {
        assert_eq!(
            route(&LayoutId::from("avrophonetic"), false),
            EngineRoute::Fixed {
                style: TypingStyle::Modern
            },
            "without the star the Delphi comparison does not match",
        );
    }

    #[test]
    fn a_fixed_layout_uses_the_old_style_setting() {
        let jatiya = LayoutId::from("National (Jatiya)");
        assert_eq!(
            route(&jatiya, false),
            EngineRoute::Fixed {
                style: TypingStyle::Modern
            },
        );
        assert_eq!(
            route(&jatiya, true),
            EngineRoute::Fixed {
                style: TypingStyle::Old
            },
        );
    }

    #[test]
    fn the_mode_toggles_between_two_values() {
        assert_eq!(KeyboardMode::default(), KeyboardMode::SysDefault);
        assert!(!KeyboardMode::default().is_bangla());
        assert_eq!(KeyboardMode::SysDefault.toggled(), KeyboardMode::Bangla);
        assert_eq!(KeyboardMode::Bangla.toggled(), KeyboardMode::SysDefault);
        assert!(KeyboardMode::Bangla.is_bangla());
    }
}
