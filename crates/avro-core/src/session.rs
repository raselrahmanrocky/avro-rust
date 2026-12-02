//! The session a shell drives: one active engine, selected the way `clsLayout`
//! selects it.
//!
//! The two fixed-layout engines are separate types ([`ModernEngine`],
//! [`OldEngine`]) and a shell cannot hold `Box<dyn Engine>` and still reach
//! `set_settings`: the trait has no such method on purpose, because a settings
//! change is not a key event. [`Session`] closes that gap without widening the
//! trait — it owns whichever engine `dispatch::route` picks, remembers the
//! settings and the mode the shell set, and replays them onto an engine it
//! rebuilds.
//!
//! **A layout switch is a new word.** `clsLayout.ProcessVKeyDown` calls
//! `ResetBuffer` when the layout, the style or the mapping changes, and the
//! engine forgets the word in progress: its glyphs were made by a table or a
//! style that is no longer active. So does [`Session`].

use avro_layout::{Layout, LayoutError, LayoutId, TypingStyle};

use crate::dispatch::{self, EngineRoute, KeyboardMode};
use crate::typing::{AnsiMapping, TypingSettings};
use crate::{Edit, Engine, KeyEvent, ModernEngine, OldEngine, OutputMode, Phase};

/// One shell's typing session: the active engine and the state a shell sets
/// live here.
///
/// See the module documentation for the rules; [`key`](Self::key) is the only
/// call a host callback needs.
#[derive(Debug, Clone)]
pub struct Session {
    state: SessionState,
    engine: ActiveEngine,
}

/// Everything a shell can set. Kept apart from the engine so a rebuild (a
/// layout or style switch) can replay it in one place.
#[derive(Debug, Clone)]
struct SessionState {
    layout: Layout,
    style: TypingStyle,
    mode: OutputMode,
    settings: TypingSettings,
    mapping: AnsiMapping,
    keyboard_mode: KeyboardMode,
}

impl SessionState {
    fn of(layout: Layout, style: TypingStyle) -> Self {
        Self {
            layout,
            style,
            mode: OutputMode::default(),
            settings: TypingSettings::default(),
            mapping: AnsiMapping::builtin(),
            // The app starts in `SysDefault`: the user turns Bengali on with
            // the toggle (plan §5.2, `enumMode`).
            keyboard_mode: KeyboardMode::SysDefault,
        }
    }

    /// The route these settings select.
    fn route(&self) -> EngineRoute {
        dispatch::route(&self.layout.id, self.style == TypingStyle::Old)
    }

    /// Whether this state names the same engine as `other`.
    ///
    /// The mapping is not part of it: a mapping switch replaces the table in
    /// the running engine ([`Engine::set_ansi_mapping`]) and clears the word,
    /// which is cheaper than rebuilding it.
    fn selects_the_same_engine_as(&self, other: &Self) -> bool {
        self.layout.id == other.layout.id && self.style == other.style
    }
}

/// The engine `route` selected. The phonetic variant lands with that engine
/// (`docs/PARITY.md`); a session cannot be built on a phonetic layout until
/// then, rather than answering keys with nothing.
#[derive(Debug, Clone)]
enum ActiveEngine {
    Modern(ModernEngine),
    Old(OldEngine),
}

impl ActiveEngine {
    fn build(state: &SessionState) -> Self {
        match state.style {
            TypingStyle::Modern => Self::Modern(ModernEngine::new(state.layout.clone())),
            TypingStyle::Old => Self::Old(OldEngine::new(state.layout.clone())),
        }
    }

    /// Replays every setting onto the engine.
    fn configure(&mut self, state: &SessionState) {
        match self {
            Self::Modern(engine) => {
                engine.set_settings(state.settings);
                engine.set_mode(state.mode);
                engine.set_ansi_mapping(state.mapping.clone());
            }
            Self::Old(engine) => {
                engine.set_settings(state.settings);
                engine.set_mode(state.mode);
                engine.set_ansi_mapping(state.mapping.clone());
            }
        }
    }

    fn key(&mut self, event: KeyEvent) -> Edit {
        match self {
            Self::Modern(engine) => engine.key(event),
            Self::Old(engine) => engine.key(event),
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Modern(engine) => engine.reset(),
            Self::Old(engine) => engine.reset(),
        }
    }

    fn set_layout(&mut self, layout: LayoutId) -> Result<(), LayoutError> {
        match self {
            Self::Modern(engine) => engine.set_layout(layout),
            Self::Old(engine) => engine.set_layout(layout),
        }
    }
}

impl Session {
    /// A session on `layout`, typed in modern style, with the default
    /// settings, Unicode output and [`KeyboardMode::SysDefault`].
    ///
    /// # Errors
    ///
    /// [`LayoutError::UnknownLayout`] when `layout` is the phonetic layout:
    /// that engine is not ported yet, and a session without an engine would
    /// silently type nothing.
    pub fn new(layout: Layout) -> Result<Self, LayoutError> {
        Self::in_style(layout, TypingStyle::Modern)
    }

    /// A session on `layout` typed in `style` (the shell's old-style setting).
    ///
    /// # Errors
    ///
    /// The same as [`new`](Self::new), and [`LayoutError::UnknownLayout`] when
    /// `layout` does not declare `style`.
    pub fn in_style(layout: Layout, style: TypingStyle) -> Result<Self, LayoutError> {
        Self::build(SessionState::of(layout, style))
    }

    fn build(state: SessionState) -> Result<Self, LayoutError> {
        if state.route() == EngineRoute::Phonetic {
            return Err(LayoutError::UnknownLayout(
                state.layout.id.as_str().to_owned(),
            ));
        }
        if !state.layout.styles.contains(&state.style) {
            return Err(LayoutError::UnknownLayout(format!(
                "{} (no `{}` style)",
                state.layout.id,
                state.style.as_str()
            )));
        }
        let mut engine = ActiveEngine::build(&state);
        engine.configure(&state);
        Ok(Self { state, engine })
    }

    /// Handles one key event through the active engine.
    ///
    /// In [`KeyboardMode::SysDefault`] every key is passed to the host
    /// ([`Edit::noop`]) and nothing is typed, which is what `enumMode` does in
    /// the Delphi dispatcher. [`Phase::Test`] always answers without mutating
    /// state, whatever the mode.
    pub fn key(&mut self, event: KeyEvent) -> Edit {
        if self.state.keyboard_mode != KeyboardMode::Bangla || event.phase != Phase::Down {
            // A query that changed state would break the TSF contract, so the
            // guard covers `Test` and `Up` as well as the off mode.
            return Edit::noop();
        }
        self.engine.key(event)
    }

    /// Forgets the word in progress.
    pub fn reset(&mut self) {
        self.engine.reset();
    }

    /// The layout the session types with.
    #[must_use]
    pub fn layout(&self) -> &LayoutId {
        &self.state.layout.id
    }

    /// The typing style the session types in.
    #[must_use]
    pub fn style(&self) -> TypingStyle {
        self.state.style
    }

    /// The output encoding.
    #[must_use]
    pub fn mode(&self) -> OutputMode {
        self.state.mode
    }

    /// The settings the session types with.
    #[must_use]
    pub fn settings(&self) -> TypingSettings {
        self.state.settings
    }

    /// The ANSI mapping the session types with (R-D21).
    #[must_use]
    pub fn ansi_mapping(&self) -> &AnsiMapping {
        &self.state.mapping
    }

    /// The engine on/off mode.
    #[must_use]
    pub fn keyboard_mode(&self) -> KeyboardMode {
        self.state.keyboard_mode
    }

    /// Switches the layout. A different layout starts a new word.
    ///
    /// # Errors
    ///
    /// [`LayoutError::UnknownLayout`] when the layout routes to the phonetic
    /// engine, or when it does not declare the session's style. A refused
    /// switch leaves the session exactly as it was.
    pub fn set_layout(&mut self, layout: Layout) -> Result<(), LayoutError> {
        let mut next = self.state.clone();
        next.layout = layout;
        self.switch(next)
    }

    /// Switches the typing style (`FullOldStyleTyping`). A different style is
    /// a different engine, so it starts a new word.
    ///
    /// # Errors
    ///
    /// [`LayoutError::UnknownLayout`] when the layout does not declare
    /// `style`.
    pub fn set_style(&mut self, style: TypingStyle) -> Result<(), LayoutError> {
        let mut next = self.state.clone();
        next.style = style;
        self.switch(next)
    }

    /// Switches the output encoding. The word in progress is abandoned: its
    /// glyphs were made in the other encoding.
    pub fn set_mode(&mut self, mode: OutputMode) {
        self.state.mode = mode;
        self.engine.configure(&self.state);
        self.engine.reset();
    }

    /// Replaces the settings. The word in progress is kept: `set_settings` on
    /// the engine only stores them, and a settings change is not a typing
    /// event.
    pub fn set_settings(&mut self, settings: TypingSettings) {
        self.state.settings = settings;
        self.engine.configure(&self.state);
    }

    /// Switches the ANSI mapping (R-D21). The word in progress is abandoned,
    /// because its glyphs came from the table being replaced.
    pub fn set_ansi_mapping(&mut self, mapping: AnsiMapping) {
        self.state.mapping = mapping;
        self.engine.configure(&self.state);
        self.engine.reset();
    }

    /// Turns Bengali input on or off. A change clears the word in progress,
    /// because a toggle is not a keystroke and the half-typed word would
    /// otherwise join the next one.
    pub fn set_keyboard_mode(&mut self, mode: KeyboardMode) {
        if self.state.keyboard_mode != mode {
            // `clsLayout.SetMode` clears the word when the mode changes, so a
            // key held across the toggle never joins two separate words.
            self.engine.reset();
        }
        self.state.keyboard_mode = mode;
    }

    /// The other keyboard mode, and the one now active (the language key).
    pub fn toggle_keyboard_mode(&mut self) -> KeyboardMode {
        let next = self.state.keyboard_mode.toggled();
        self.set_keyboard_mode(next);
        next
    }

    /// Replaces the state, rebuilding the engine only when the route changed.
    fn switch(&mut self, next: SessionState) -> Result<(), LayoutError> {
        if next.route() == EngineRoute::Phonetic || !next.layout.styles.contains(&next.style) {
            // Ask `build` for the refusal, so the caller sees the same error a
            // fresh session would get; nothing on `self` has changed yet.
            return Self::build(next).map(|_| ());
        }
        let rebuild = !next.selects_the_same_engine_as(&self.state);
        if rebuild {
            let mut engine = ActiveEngine::build(&next);
            engine.configure(&next);
            self.engine = engine;
        } else {
            if self.state.layout.id != next.layout.id {
                self.engine.set_layout(next.layout.id.clone())?;
                self.engine.reset();
            }
        }
        self.state = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use avro_layout::keymap::Suffix;

    use super::*;

    const VK_J: u32 = 0x4A;

    fn layout() -> Layout {
        let mut layout = Layout::new(LayoutId::from("national-jatiya"), "Jatiya");
        layout.styles = vec![TypingStyle::Modern, TypingStyle::Old];
        layout.keys.insert((VK_J, Suffix::Normal), "ক".to_owned());
        layout
    }

    fn down(vk: u32) -> KeyEvent {
        KeyEvent::key(vk, Phase::Down)
    }

    #[test]
    fn the_default_session_passes_keys_through() {
        let mut session = Session::new(layout()).expect("fixed layout");
        assert_eq!(session.keyboard_mode(), KeyboardMode::SysDefault);
        assert_eq!(session.key(down(VK_J)), Edit::noop());
    }

    #[test]
    fn bangla_mode_types_and_a_toggle_restores_it() {
        let mut session = Session::new(layout()).expect("fixed layout");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        assert_eq!(session.key(down(VK_J)).insert, "ক");
        session.toggle_keyboard_mode();
        assert_eq!(session.key(down(VK_J)), Edit::noop());
        session.toggle_keyboard_mode();
        // The toggle cleared the word, so the next key appends rather than
        // rewriting the one typed before it.
        assert_eq!(session.key(down(VK_J)).insert, "ক");
    }

    #[test]
    fn test_events_never_reach_the_engine() {
        let mut session = Session::new(layout()).expect("fixed layout");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        assert_eq!(session.key(down(VK_J).test()), Edit::noop());
        assert_eq!(session.key(down(VK_J)).insert, "ক");
    }

    #[test]
    fn settings_are_visible_through_the_facade() {
        let mut session = Session::new(layout()).expect("fixed layout");
        let settings = TypingSettings {
            numpad_bangla: false,
            ..TypingSettings::default()
        };
        session.set_settings(settings);
        assert_eq!(session.settings(), settings);
    }

    #[test]
    fn the_phonetic_layout_has_no_session_yet() {
        let phonetic = Layout::new(LayoutId::from(dispatch::PHONETIC_LAYOUT_ID), "Phonetic");
        let error = Session::new(phonetic).expect_err("not ported");
        assert!(error.to_string().contains("avrophonetic*"), "{error}");
    }

    #[test]
    fn a_layout_without_the_style_is_refused_and_nothing_changes() {
        let mut modern = layout();
        modern.styles = vec![TypingStyle::Modern];
        let mut session = Session::in_style(modern, TypingStyle::Modern).expect("modern");
        let error = session.set_style(TypingStyle::Old).expect_err("old");
        assert!(error.to_string().contains("old"), "{error}");
        assert_eq!(session.style(), TypingStyle::Modern);
    }

    #[test]
    fn a_style_switch_rebuilds_the_engine() {
        let mut session = Session::new(layout()).expect("fixed layout");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        session.key(down(VK_J));
        session.set_style(TypingStyle::Old).expect("old style");
        assert_eq!(session.style(), TypingStyle::Old);
        assert_eq!(session.key(down(VK_J)).insert, "ক");
    }

    #[test]
    fn a_layout_switch_mid_word_starts_a_new_word() {
        let mut session = Session::new(layout()).expect("fixed layout");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        session.key(down(VK_J));
        let mut other = Layout::new(LayoutId::from("alias"), "Alias");
        other.styles = vec![TypingStyle::Modern];
        other.keys.insert((VK_J, Suffix::Normal), "খ".to_owned());
        session.set_layout(other).expect("same route");
        assert_eq!(session.layout().as_str(), "alias");
        assert_eq!(session.key(down(VK_J)).insert, "খ");
    }

    #[test]
    fn a_mode_switch_keeps_the_settings_and_resets_the_word() {
        let mut session = Session::new(layout()).expect("fixed layout");
        let settings = TypingSettings {
            fix_chandra: false,
            ..TypingSettings::default()
        };
        session.set_settings(settings);
        session.set_mode(OutputMode::Ansi);
        assert_eq!(session.settings(), settings);
        assert_eq!(session.mode(), OutputMode::Ansi);
    }
}
