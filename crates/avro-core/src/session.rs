//! The session a shell drives: one active engine, selected the way `clsLayout`
//! selects it.
//!
//! The engines are separate types ([`ModernEngine`], [`OldEngine`],
//! [`PhoneticEngine`]) and a shell cannot hold `Box<dyn Engine>` and still reach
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
use crate::learned::LearnedWords;
use crate::settings::{EngineSettings, PhoneticSettings, SettingsError, SuggestionMode};
use crate::studio_fixed::StudioFixedEngine;
use crate::typing::{AnsiMapping, TypingSettings};
use crate::{Edit, Engine, KeyEvent, ModernEngine, OldEngine, OutputMode, Phase, PhoneticEngine};

/// One shell's typing session: the active engine and the state a shell sets
/// live here.
///
/// See the module documentation for the rules; [`key`](Self::key) is the only
/// call a host callback needs.
#[derive(Debug, Clone)]
pub struct Session {
    state: SessionState,
    engine: ActiveEngine,
    /// The words the user has committed for prefixes (R-D44). It lives on the
    /// session, not in a file, so `avro-core` still does no I/O: a shell loads
    /// it, hands it over, and persists what it hands back.
    learned: LearnedWords,
}

/// Everything a shell can set. Kept apart from the engine so a rebuild (a
/// layout or style switch) can replay it in one place.
#[derive(Debug, Clone)]
struct SessionState {
    layout: Layout,
    style: TypingStyle,
    mode: OutputMode,
    settings: TypingSettings,
    phonetic: PhoneticSettings,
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
            phonetic: PhoneticSettings::default(),
            mapping: AnsiMapping::builtin(),
            // The app starts in `SysDefault`: the user turns Bengali on with
            // the toggle (plan §5.2, `enumMode`).
            keyboard_mode: KeyboardMode::SysDefault,
        }
    }

    /// The route these settings select.
    fn route(&self) -> EngineRoute {
        dispatch::route_layout(&self.layout, self.style == TypingStyle::Old)
    }

    /// Whether this state runs the same engine as `other`, holding the same
    /// layout.
    ///
    /// A different layout is a rebuild even when the route agrees, because an
    /// engine holds the layout it was built on. The phonetic and studio fixed
    /// engines have one engine whatever the style says; the legacy fixed ones
    /// have two.
    fn selects_the_same_engine_as(&self, other: &Self) -> bool {
        let route = self.route();
        self.layout.id == other.layout.id
            && (matches!(route, EngineRoute::Phonetic | EngineRoute::StudioFixed)
                || route == other.route())
    }
}

/// The engine `route` selected.
#[derive(Debug, Clone)]
enum ActiveEngine {
    Modern(ModernEngine),
    Old(OldEngine),
    Phonetic(PhoneticEngine),
    StudioFixed(StudioFixedEngine),
}

impl ActiveEngine {
    fn build(state: &SessionState) -> Self {
        match state.route() {
            EngineRoute::Phonetic => Self::Phonetic(PhoneticEngine::new(state.layout.clone())),
            EngineRoute::StudioFixed => {
                Self::StudioFixed(StudioFixedEngine::new(state.layout.clone()))
            }
            EngineRoute::Fixed { style } => match style {
                TypingStyle::Modern => Self::Modern(ModernEngine::new(state.layout.clone())),
                TypingStyle::Old => Self::Old(OldEngine::new(state.layout.clone())),
            },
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
            Self::Phonetic(engine) => {
                engine.set_settings(state.settings);
                engine.set_phonetic_settings(state.phonetic);
                engine.set_mode(state.mode);
                engine.set_ansi_mapping(state.mapping.clone());
            }
            Self::StudioFixed(engine) => {
                engine.set_settings(state.settings);
                engine.set_mode(state.mode);
                engine.set_ansi_mapping(state.mapping.clone());
                engine.set_style(state.style);
            }
        }
    }

    fn key(&mut self, event: KeyEvent) -> Edit {
        match self {
            Self::Modern(engine) => engine.key(event),
            Self::Old(engine) => engine.key(event),
            Self::Phonetic(engine) => engine.key(event),
            Self::StudioFixed(engine) => engine.key(event),
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Modern(engine) => engine.reset(),
            Self::Old(engine) => engine.reset(),
            Self::Phonetic(engine) => engine.reset(),
            Self::StudioFixed(engine) => engine.reset(),
        }
    }

    fn finish_word(&mut self) {
        match self {
            // The fixed engines have no half-typed word to finish.
            Self::Modern(_) | Self::Old(_) | Self::StudioFixed(_) => {}
            Self::Phonetic(engine) => engine.finish_word(),
        }
    }
}

impl Session {
    /// A session on `layout`, typed in modern style, with the default
    /// settings, Unicode output and [`KeyboardMode::SysDefault`].
    ///
    /// # Errors
    ///
    /// [`LayoutError::UnknownLayout`] when `layout` is a fixed layout that does
    /// not declare the modern style. The phonetic layout always opens: its
    /// engine has no styles to declare.
    pub fn new(layout: Layout) -> Result<Self, LayoutError> {
        Self::in_style(layout, TypingStyle::Modern)
    }

    /// A session on `layout` typed in `style` (the shell's old-style setting).
    ///
    /// # Errors
    ///
    /// The same as [`new`](Self::new): [`LayoutError::UnknownLayout`] when a
    /// fixed layout does not declare `style`. A phonetic layout ignores the
    /// style -- one grammar, one mode -- and opens either way.
    pub fn in_style(layout: Layout, style: TypingStyle) -> Result<Self, LayoutError> {
        Self::build(SessionState::of(layout, style))
    }

    fn build(state: SessionState) -> Result<Self, LayoutError> {
        if !declares_style(&state) {
            return Err(LayoutError::UnknownLayout(format!(
                "{} (no `{}` style)",
                state.layout.id,
                state.style.as_str()
            )));
        }
        let mut engine = ActiveEngine::build(&state);
        engine.configure(&state);
        Ok(Self {
            state,
            engine,
            learned: LearnedWords::new(),
        })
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

    /// The keys typed since the word began, when the active engine keeps
    /// them. Only the phonetic engine does: a fixed layout types straight
    /// from its table and has no key buffer to show.
    #[must_use]
    pub fn keys(&self) -> Option<&str> {
        match &self.engine {
            ActiveEngine::Phonetic(engine) => Some(engine.keys()),
            ActiveEngine::Modern(_) | ActiveEngine::Old(_) | ActiveEngine::StudioFixed(_) => None,
        }
    }

    /// The Bengali word a fixed layout has typed so far, or `None` for the
    /// phonetic engine (which exposes its roman keys through [`keys`](Self::keys)).
    #[must_use]
    pub fn fixed_word(&self) -> Option<String> {
        match &self.engine {
            ActiveEngine::Modern(engine) => Some(engine.buffer().to_owned()),
            ActiveEngine::Old(engine) => Some(engine.buffer().to_owned()),
            ActiveEngine::StudioFixed(engine) => Some(engine.buffer()),
            ActiveEngine::Phonetic(_) => None,
        }
    }

    /// Whether the session holds a word in progress.
    ///
    /// This is the question a shell's key sink asks before it takes a boundary
    /// key: with no word in progress there is nothing to finish, so `Enter`
    /// belongs to the application and `Space` is typed by it. It is `false`
    /// after `Space`, `Enter`, `Escape` and every other commit, because the
    /// engine clears its buffers there (R-D43).
    ///
    /// A fixed layout keeps no buffer at all, so it always answers `false`:
    /// its keys are typed straight from the table.
    #[must_use]
    pub fn is_composing(&self) -> bool {
        match &self.engine {
            ActiveEngine::Phonetic(engine) => engine.is_composing(),
            ActiveEngine::Modern(_) | ActiveEngine::Old(_) | ActiveEngine::StudioFixed(_) => false,
        }
    }

    /// The text the engine would put on screen for the word in progress.
    ///
    /// The open composition ends with this text: earlier words can share the
    /// same composition, so a replacement has to erase exactly these units
    /// rather than the whole composition. Only the phonetic engine renders a
    /// word ahead of the keys; a fixed layout types straight from its table.
    #[must_use]
    pub fn preview(&self) -> Option<String> {
        match &self.engine {
            ActiveEngine::Phonetic(engine) => Some(engine.preview()),
            ActiveEngine::Modern(_) | ActiveEngine::Old(_) | ActiveEngine::StudioFixed(_) => None,
        }
    }

    /// Tells the engine what the document now shows for the word in progress.
    ///
    /// A shell that previews a different spelling (the row the user moved to
    /// with the arrow keys) rewrites the composition itself, so the engine's
    /// next diff has to start from that text rather than from the word its own
    /// keys spelled.
    pub fn adopt_preview(&mut self, text: &str) {
        if let ActiveEngine::Phonetic(engine) = &mut self.engine {
            engine.adopt(text);
        }
    }

    /// The candidate list for the word being typed.
    ///
    /// A phonetic session offers its transliteration and dictionary words. A
    /// fixed session offers the Bengali word it has typed so far followed by the
    /// fixed-layout dictionary words that start with it; before the first
    /// character there is nothing to suggest and the answer is `None`.
    ///
    /// The session's own [`LearnedWords`] are filled into the options, so a word
    /// the user has committed for these keys outranks a word nobody has chosen
    /// (R-D44). The two rows [`suggest`](crate::suggestion::suggest) pins are
    /// decided afterwards: the first stays the word the composition shows and
    /// the second the raw keys, so learning can never move the row that Space
    /// commits or the row a user reaches for English.
    #[must_use]
    pub fn suggestion(&self, options: &crate::SuggestionOptions<'_>) -> Option<crate::Suggestion> {
        match &self.engine {
            ActiveEngine::Phonetic(engine) => {
                let phonetic = &self.state.phonetic;
                let mut options = options.clone();
                options.learned = Some(&self.learned);
                if !options.include_english || !phonetic.include_english {
                    options.include_english = false;
                }
                if !phonetic.auto_correct {
                    options.autocorrect = None;
                }
                if !phonetic.remember_choice {
                    options.picks = None;
                }
                match phonetic.suggestion_mode {
                    SuggestionMode::Dictionary => {
                        if !phonetic.include_emoji {
                            options.include_emoji = false;
                        }
                    }
                    SuggestionMode::Character => {
                        options.include_dictionary = false;
                        options.autocorrect = None;
                        options.picks = None;
                        options.learned = None;
                        if !phonetic.include_emoji {
                            options.include_emoji = false;
                        }
                    }
                    SuggestionMode::ClassicOnly => {
                        options.include_dictionary = false;
                        options.include_emoji = false;
                        options.include_english = false;
                        options.autocorrect = None;
                        options.picks = None;
                        options.learned = None;
                        options.limit = 1;
                    }
                }
                Some(engine.suggestion(&options))
            }
            ActiveEngine::Modern(engine) => self.fixed_suggestion(engine.buffer(), options),
            ActiveEngine::Old(engine) => self.fixed_suggestion(engine.buffer(), options),
            ActiveEngine::StudioFixed(engine) => self.fixed_suggestion(&engine.buffer(), options),
        }
    }

    /// Builds the candidate list for a fixed layout's typed word.
    fn fixed_suggestion(
        &self,
        prefix: &str,
        options: &crate::SuggestionOptions<'_>,
    ) -> Option<crate::Suggestion> {
        if prefix.is_empty() {
            return None;
        }
        let mut options = options.clone();
        options.learned = Some(&self.learned);
        options.include_english = false;
        options.autocorrect = None;
        Some(crate::suggestion::suggest_fixed(prefix, &options))
    }

    /// The words the user has committed for prefixes.
    #[must_use]
    pub fn learned_words(&self) -> &LearnedWords {
        &self.learned
    }

    /// Replaces the learned store, which is what a shell does at activation.
    pub fn set_learned_words(&mut self, learned: LearnedWords) {
        self.learned = learned;
    }

    /// Records `word` as the user's choice for the keys typed so far.
    ///
    /// A shell calls this when the user picks a candidate, **before** it resets
    /// the engine, so the keys are still the prefix the word was chosen for.
    /// Answers whether the store changed: an empty buffer or an empty word is
    /// not a choice.
    pub fn learn(&mut self, word: &str) -> bool {
        let keys = self
            .keys()
            .filter(|keys| !keys.is_empty())
            .map(str::to_owned)
            .or_else(|| self.fixed_word().filter(|word| !word.is_empty()));
        let Some(keys) = keys else {
            return false;
        };
        self.learned.record(&keys, word)
    }

    /// Records `word` as the user's choice for `keys`, which is what a shell
    /// with its own prefix source (a stored suggestion) calls.
    pub fn learn_for(&mut self, keys: &str, word: &str) -> bool {
        self.learned.record(keys, word)
    }

    /// The learned store as the JSON a shell writes to disk.
    #[must_use]
    pub fn learned_json(&self) -> String {
        self.learned.to_json()
    }

    /// Loads a learned store from the JSON a previous activation wrote.
    ///
    /// A file that is not this shape is refused and leaves the session
    /// unchanged, so a hand-edited typo costs one session of learning rather
    /// than stopping the shell.
    pub fn load_learned_json(&mut self, text: &str) -> bool {
        match LearnedWords::from_json(text) {
            Some(learned) => {
                self.learned = learned;
                true
            }
            None => false,
        }
    }

    /// Forgets the word in progress.
    pub fn reset(&mut self) {
        self.engine.reset();
    }

    /// Finishes the word in progress while keeping the committed-text history.
    ///
    /// The phonetic engine uses this at a punctuation boundary: the text is
    /// already in the document, but the next key must start a new grammar
    /// buffer. Fixed layouts have no buffered word, so finishing one is a
    /// no-op for them.
    pub fn finish_word(&mut self) {
        self.engine.finish_word();
    }

    /// The layout the session types with.
    #[must_use]
    pub fn layout(&self) -> &LayoutId {
        &self.state.layout.id
    }

    /// Whether the session is running the phonetic engine rather than a fixed
    /// layout engine.
    #[must_use]
    pub fn is_phonetic(&self) -> bool {
        self.state.route() == EngineRoute::Phonetic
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

    /// The phonetic options the session types with.
    #[must_use]
    pub fn phonetic_settings(&self) -> PhoneticSettings {
        self.state.phonetic
    }

    /// The ANSI mapping the session types with (R-D21).
    #[must_use]
    pub fn ansi_mapping(&self) -> &AnsiMapping {
        &self.state.mapping
    }

    /// Renders committed text the way the shell must put it on screen in the
    /// session's output mode: unchanged in Unicode, converted through the
    /// active ANSI mapping in ANSI mode. Candidate rows and committed words
    /// are rendered with this call so a Bijoy session can never drift from
    /// what the engine's edits put there.
    #[must_use]
    pub fn render_output(&self, text: &str) -> String {
        match self.state.mode {
            OutputMode::Unicode => text.to_owned(),
            OutputMode::Ansi => self.state.mapping.convert(text),
        }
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
    /// [`LayoutError::UnknownLayout`] when a fixed layout does not declare the
    /// session's style. A refused switch leaves the session exactly as it was.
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
    /// [`LayoutError::UnknownLayout`] when a fixed layout does not declare
    /// `style`. A phonetic layout accepts any style and types the same either
    /// way.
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

    /// Hot-reloads layout, style, output encoding, typing flags and phonetic
    /// options from one settings record.
    ///
    /// `layout_json` and `ansi_mapping_json` carry the layout and ANSI mapping
    /// documents when the caller has them; the core parses them and does no
    /// I/O of its own. A layout, style or encoding change starts a new word
    /// (the glyphs were made by the old tables); a change to the typing or
    /// phonetic flags keeps the word in progress. The learned words are never
    /// touched.
    ///
    /// # Errors
    ///
    /// [`SettingsError::Layout`] when the layout JSON is invalid or the layout
    /// does not declare the requested style, [`SettingsError::Mapping`] when
    /// the ANSI mapping JSON is invalid. A refused record leaves the session
    /// exactly as it was.
    pub fn apply_settings(
        &mut self,
        settings: &EngineSettings,
        layout_json: Option<&str>,
        ansi_mapping_json: Option<&str>,
    ) -> Result<(), SettingsError> {
        let layout = crate::settings::resolve_layout(settings, layout_json, &self.state.layout)?;
        let mapping = crate::settings::resolve_mapping(ansi_mapping_json)?;
        let old = self.state.clone();
        let next = SessionState {
            layout,
            style: settings.style,
            mode: settings.output_mode,
            settings: settings.typing,
            phonetic: settings.phonetic,
            mapping,
            keyboard_mode: old.keyboard_mode,
        };
        if !declares_style(&next) {
            return Err(SettingsError::Layout(LayoutError::UnknownLayout(format!(
                "{} (no `{}` style)",
                next.layout.id,
                next.style.as_str()
            ))));
        }
        let layout_changed = next.layout != old.layout;
        let encoding_changed = next.mode != old.mode
            || ansi_mapping_json.is_some()
            || next.mapping.to_string() != old.mapping.to_string();
        if !next.selects_the_same_engine_as(&old) || layout_changed {
            let mut engine = ActiveEngine::build(&next);
            engine.configure(&next);
            self.engine = engine;
        } else {
            self.engine.configure(&next);
            if encoding_changed {
                self.engine.reset();
            }
        }
        self.state = next;
        Ok(())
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
        if !declares_style(&next) {
            // Ask `build` for the refusal, so the caller sees the same error a
            // fresh session would get; nothing on `self` has changed yet.
            return Self::build(next).map(|_| ());
        }
        if !next.selects_the_same_engine_as(&self.state) {
            let mut engine = ActiveEngine::build(&next);
            engine.configure(&next);
            self.engine = engine;
        } else {
            self.engine.configure(&next);
        }
        self.state = next;
        Ok(())
    }
}

/// Whether the state's layout can type in its style.
///
/// The phonetic route has one engine and no styles, so its layouts declare
/// none and the check does not apply.
fn declares_style(state: &SessionState) -> bool {
    matches!(
        state.route(),
        EngineRoute::Phonetic | EngineRoute::StudioFixed
    ) || state.layout.styles.contains(&state.style)
}

#[cfg(test)]
mod tests {
    use avro_layout::keymap::Suffix;

    use super::*;
    use crate::SuggestionOptions;

    /// The Win32 virtual keys the engine reads directly.
    const VK_RETURN: u32 = 0x0D;
    const VK_SPACE: u32 = 0x20;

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

    fn phonetic() -> Layout {
        Layout::new(LayoutId::from(dispatch::PHONETIC_LAYOUT_ID), "Phonetic")
    }

    #[test]
    fn a_phonetic_session_offers_the_raw_keys_as_the_second_candidate() {
        // R-D40: in phonetic mode the row after the preedit is the buffer as
        // typed, so a user who meant English is one Down away from it.
        let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        for vk in [0x41, 0x4D, 0x49] {
            session.key(down(vk));
        }
        let options = SuggestionOptions {
            include_english: true,
            ..SuggestionOptions::default()
        };
        let list = session.suggestion(&options).expect("phonetic has a list");
        assert_eq!(list.phonetic(), "আমি");
        assert_eq!(list.candidates()[0].text(), "আমি");
        assert_eq!(list.candidates()[1].text(), "ami");
        assert_eq!(list.selected(), 0);
    }

    #[test]
    fn a_fixed_layout_suggests_words_for_the_typed_bengali_prefix() {
        // A fixed layout types Bengali script, so the first row is the typed
        // word itself and dictionary words starting with it follow. The raw
        // roman keys are not relevant and are never added.
        let mut session = Session::new(layout()).expect("fixed layout");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        assert!(session.suggestion(&SuggestionOptions::default()).is_none());
        let _ = session.key(down(VK_J));
        let options = SuggestionOptions {
            include_english: true,
            ..SuggestionOptions::default()
        };
        let list = session
            .suggestion(&options)
            .expect("a fixed layout suggests after a character");
        assert_eq!(list.candidates()[0].text(), "ক");
        assert_eq!(list.candidates()[0].text(), list.phonetic());
        assert!(list.len() > 1);
        assert!(!list.texts().any(|text| text == "j"));
    }

    #[test]
    fn the_phonetic_layout_types_through_its_own_engine() {
        // The layout has no keys at all: the grammar does not read one.
        let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        assert_eq!(session.key(down(0x4B)).insert, "ক");
        assert_eq!(session.key(down(0x4F)), Edit::swallow());
        assert_eq!(session.key(down(0x54)).insert, "ত");
    }

    #[test]
    fn space_ends_the_word_and_leaves_the_session_with_nothing_in_progress() {
        // The Telegram bug: after `amar` + `Space` the shell must be able to say
        // "I hold nothing", so the next `Enter` is the host's. A session that
        // still reported a word in progress would eat it (R-D43).
        let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        for vk in [0x41, 0x4D, 0x41, 0x52] {
            session.key(down(vk));
        }
        assert_eq!(session.preview().as_deref(), Some("আমার"));
        assert!(session.is_composing(), "the word is in progress");

        let edit = session.key(down(VK_SPACE));
        assert!(edit.commit, "Space finishes the word");
        assert_eq!(edit.erase, 0, "the word stays on screen");
        assert!(
            !session.is_composing(),
            "nothing is in progress after Space"
        );
        assert_eq!(session.keys(), Some(""), "the key buffer is empty");
        assert_eq!(session.preview().as_deref(), Some(""));
        // A second Space, and the Enter after it, have nothing to finish.
        assert!(!session.is_composing());
    }

    #[test]
    fn every_commit_leaves_the_session_with_nothing_in_progress() {
        // `Space`, `Enter`, `Tab` and `Escape` all end the word, so none of them
        // may leave a buffer a later boundary key would still want to finish.
        for commit_key in [VK_SPACE, VK_RETURN, 0x09] {
            let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
            session.set_keyboard_mode(KeyboardMode::Bangla);
            for vk in [0x41, 0x4D] {
                session.key(down(vk));
            }
            assert!(session.is_composing());
            session.key(down(commit_key));
            assert!(
                !session.is_composing(),
                "{commit_key:#x} must clear the word in progress"
            );
        }
    }

    #[test]
    fn a_committed_choice_is_learned_and_ranks_next_time() {
        // R-D44 end to end: pick a candidate, and the next time the same keys
        // are typed that word leads the rows below the two pinned ones.
        let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        for vk in [0x41, 0x4D, 0x41, 0x52] {
            session.key(down(vk));
        }
        assert_eq!(session.keys(), Some("amar"));
        let options = SuggestionOptions {
            limit: 40,
            ..SuggestionOptions::default()
        };
        let before = session.suggestion(&options).expect("a list");
        let chosen = "হামার";
        assert!(
            before.texts().any(|text| text == chosen),
            "the dictionary offers it"
        );

        // The shell records the pick before it resets the engine.
        assert!(session.learn(chosen));
        assert_eq!(session.learned_words().count("amar", chosen), 1);
        // A second pick of the same word counts twice.
        assert!(session.learn(chosen));
        assert_eq!(session.learned_words().count("amar", chosen), 2);

        // The same keys, a fresh list: the chosen word now leads the rest.
        let after = session.suggestion(&options).expect("a list");
        assert_eq!(
            after.candidates()[0].text(),
            "আমার",
            "row one is the preedit"
        );
        assert_eq!(after.candidates()[1].text(), chosen, "the learned word");
    }

    #[test]
    fn learning_needs_a_word_in_progress() {
        let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        // Nothing typed: there is no prefix to remember a word for.
        assert!(!session.learn("আমার"));
        assert!(session.learned_words().is_empty());
        // `learn_for` is the explicit form a shell with its own prefix uses.
        assert!(session.learn_for("amar", "আমার"));
        assert_eq!(session.learned_words().count("amar", "আমার"), 1);
        assert!(!session.learn_for("amar", ""));
        assert!(!session.learn_for("", "আমার"));
    }

    #[test]
    fn a_learned_store_round_trips_through_the_session() {
        // This is the whole persistence contract `avro-core` has: a shell asks
        // for a string and gives one back. No path, no file, no I/O.
        let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        session.learn_for("amar", "হামার");
        session.learn_for("bhalo", "ভালো");
        let json = session.learned_json();

        let mut restored = Session::new(phonetic()).expect("the phonetic layout opens");
        assert!(restored.load_learned_json(&json));
        assert_eq!(restored.learned_words(), session.learned_words());
        assert_eq!(restored.learned_words().count("amar", "হামার"), 1);

        // A broken file is refused and leaves the store alone.
        let kept = restored.learned_words().clone();
        assert!(!restored.load_learned_json("not json"));
        assert_eq!(restored.learned_words(), &kept);

        // An explicit replacement works too.
        let mut replaced = Session::new(phonetic()).expect("the phonetic layout opens");
        replaced.set_learned_words(LearnedWords::new());
        assert!(replaced.learned_words().is_empty());
    }

    #[test]
    fn a_fixed_layout_learns_and_ranks_its_own_word() {
        let mut session = Session::new(layout()).expect("fixed layout");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        session.key(down(VK_J));
        assert!(session.learn("কথা"), "the typed Bengali word is the key");
        assert_eq!(session.learned_words().count("ক", "কথা"), 1);
        assert!(session.learn_for("ক", "কথা"));
        let options = SuggestionOptions::default();
        let list = session.suggestion(&options).expect("fixed suggestions");
        assert_eq!(list.candidates()[0].text(), "ক");
        assert!(list.texts().any(|text| text == "কথা"));
    }

    #[test]
    fn a_fixed_layout_never_reports_a_word_in_progress() {
        // A fixed layout types straight from its table, so it has no buffer for
        // a boundary key to finish.
        let mut session = Session::new(layout()).expect("fixed layout");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        assert!(!session.is_composing());
        session.key(down(VK_J));
        assert!(!session.is_composing());
    }

    #[test]
    fn a_phonetic_layout_has_one_engine_whatever_the_style() {
        let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        session.key(down(0x4B));
        session.set_style(TypingStyle::Old).expect("any style");
        assert_eq!(session.style(), TypingStyle::Old);
        // The word is still there -- `k` joins the one already typed -- which
        // is what a phonetic engine does and a fixed one cannot.
        assert_eq!(session.key(down(0x4B)).insert, "\u{09CD}ক");
    }

    #[test]
    fn a_switch_from_a_fixed_layout_to_the_phonetic_one_starts_a_new_word() {
        let mut session = Session::new(layout()).expect("fixed layout");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        session.key(down(VK_J));
        session
            .set_layout(phonetic())
            .expect("the phonetic layout opens");
        assert_eq!(session.layout().as_str(), dispatch::PHONETIC_LAYOUT_ID);
        assert_eq!(session.key(down(0x4B)).insert, "ক");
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

    #[test]
    fn settings_hot_reload_switches_phonetic_to_ansi_and_keeps_learned_words() {
        let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        assert!(session.learn_for("k", "ক"));
        session.key(down(0x4B));
        let settings = EngineSettings {
            output_mode: OutputMode::Ansi,
            ..EngineSettings::default()
        };
        session
            .apply_settings(&settings, None, None)
            .expect("the settings apply");
        assert_eq!(session.mode(), OutputMode::Ansi);
        assert_eq!(session.learned_words().count("k", "ক"), 1);
        // The word in progress was made in the other encoding, so it went.
        assert_eq!(session.keys(), Some(""));
        assert_eq!(session.key(down(0x4B)).insert, "K");
    }

    #[test]
    fn typing_and_phonetic_flags_keep_the_word_in_progress() {
        let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        for vk in [0x4B, 0x4F] {
            session.key(down(vk));
        }
        assert_eq!(session.keys(), Some("ko"));
        let settings = EngineSettings {
            phonetic: PhoneticSettings {
                include_english: false,
                suggestion_mode: SuggestionMode::ClassicOnly,
                ..PhoneticSettings::default()
            },
            ..EngineSettings::default()
        };
        session
            .apply_settings(&settings, None, None)
            .expect("the settings apply");
        // The flags changed, the layout and encoding did not: the word stays.
        assert_eq!(session.keys(), Some("ko"));
        assert_eq!(session.phonetic_settings(), settings.phonetic);
        let list = session
            .suggestion(&SuggestionOptions {
                include_english: true,
                ..SuggestionOptions::default()
            })
            .expect("a phonetic session has a list");
        assert_eq!(
            list.len(),
            1,
            "classic mode offers only the transliteration"
        );
    }

    #[test]
    fn switching_to_a_fixed_old_layout_resets_and_types_from_the_new_table() {
        let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        session.key(down(0x4B));
        let document = r#"{
            "schema": 1,
            "version": 5,
            "id": "test-fixed",
            "name": "Test Fixed",
            "styles": ["modern", "old"],
            "keys": { "Key_J_Normal": "খ" }
        }"#;
        let settings = EngineSettings {
            layout_id: LayoutId::from("test-fixed"),
            layout_name: "Test Fixed".to_owned(),
            style: TypingStyle::Old,
            ..EngineSettings::default()
        };
        session
            .apply_settings(&settings, Some(document), None)
            .expect("the fixed layout loads");
        assert_eq!(session.layout().as_str(), "test-fixed");
        assert_eq!(session.style(), TypingStyle::Old);
        assert_eq!(session.keys(), None, "a fixed layout keeps no key buffer");
        let edit = session.key(down(VK_J));
        assert!(edit.insert.contains('খ'), "{edit:?}");
    }

    #[test]
    fn invalid_settings_are_refused_without_changing_the_session() {
        let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        session.key(down(0x4B));
        let settings = EngineSettings {
            output_mode: OutputMode::Ansi,
            ..EngineSettings::default()
        };
        let error = session
            .apply_settings(&settings, Some("not json"), None)
            .expect_err("a broken layout is refused");
        assert!(matches!(error, SettingsError::Layout(_)), "{error}");
        let error = session
            .apply_settings(&settings, None, Some("{}"))
            .expect_err("a broken mapping is refused");
        assert!(matches!(error, SettingsError::Mapping(_)), "{error}");
        assert_eq!(session.mode(), OutputMode::Unicode);
        assert_eq!(session.keys(), Some("k"));
    }

    #[test]
    fn a_fixed_layout_without_the_requested_style_is_refused_and_keeps_the_session() {
        let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
        let document = r#"{
            "schema": 1,
            "version": 5,
            "id": "modern-only",
            "styles": ["modern"],
            "keys": { "Key_J_Normal": "খ" }
        }"#;
        let settings = EngineSettings {
            layout_id: LayoutId::from("modern-only"),
            layout_name: "Modern Only".to_owned(),
            style: TypingStyle::Old,
            ..EngineSettings::default()
        };
        let error = session
            .apply_settings(&settings, Some(document), None)
            .expect_err("old style is not declared");
        assert!(matches!(error, SettingsError::Layout(_)), "{error}");
        assert_eq!(session.layout().as_str(), dispatch::PHONETIC_LAYOUT_ID);
        assert_eq!(session.style(), TypingStyle::Modern);
    }

    #[test]
    fn a_custom_ansi_mapping_document_is_applied() {
        let mut session = Session::new(phonetic()).expect("the phonetic layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        let settings = EngineSettings {
            output_mode: OutputMode::Ansi,
            ..EngineSettings::default()
        };
        // Any valid mapping document replaces the built-in table.
        let document = r#"{"Constants": {"TEST": {"Value": "Z", "UnicodeKey": "ক"}}}"#;
        session
            .apply_settings(&settings, None, Some(document))
            .expect("the mapping loads");
        assert_eq!(session.mode(), OutputMode::Ansi);
        let edit = session.key(down(0x4B));
        assert!(!edit.insert.is_empty(), "{edit:?}");
    }
}
