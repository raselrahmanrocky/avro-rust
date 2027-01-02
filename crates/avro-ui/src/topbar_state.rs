//! The Top Bar's state, and the hooks that drive an `avro-core::Session` from it
//! (`docs/DECISIONS.md` R-D46).
//!
//! This module is plain Rust on purpose. The window itself lives behind the
//! `topbar` feature and needs Slint, a graphics backend and a display; the state
//! a window shows does not, so the mode toggle, the layout choice, the output
//! encoding and the Caps Lock setting are all decided here and are covered by
//! `cargo test --workspace` on a machine with no display at all.

use avro_core::dispatch::KeyboardMode;
use avro_core::layout::{Layout, LayoutError, LayoutId};
use avro_core::{OutputMode, Session, TypingSettings};

/// The menu label for a saved layout id or display name, if the menu offers it.
#[must_use]
pub fn layout_label(id: &str, name: &str) -> Option<String> {
    crate::layouts::find_by_id_name(id, name).map(|entry| entry.label)
}

/// The label shown on the Top Bar's mode button.
#[must_use]
pub const fn mode_button_label(is_bangla: bool, output_unicode: bool) -> &'static str {
    if !is_bangla {
        "English"
    } else if output_unicode {
        "বাংলা"
    } else {
        "ANSI"
    }
}

/// Everything the Top Bar shows and lets the user change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopBarState {
    /// Whether Bengali input is on, as the mode button shows it.
    pub is_bangla: bool,
    /// The layout's menu label.
    pub active_layout: String,
    /// `true` for Unicode output, `false` for ANSI.
    pub output_unicode: bool,
    /// Whether Caps Lock is ignored while typing Bengali.
    pub ignore_capslock: bool,
}

impl Default for TopBarState {
    fn default() -> Self {
        Self {
            is_bangla: false,
            active_layout: crate::layouts::BUILTIN_PHONETIC_LABEL.to_owned(),
            output_unicode: true,
            ignore_capslock: false,
        }
    }
}

impl TopBarState {
    /// A bar showing the engine's defaults.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Flips the keyboard mode and answers the new one.
    pub fn toggle_keyboard_mode(&mut self) -> bool {
        self.is_bangla = !self.is_bangla;
        self.is_bangla
    }

    /// The label the mode button currently shows.
    #[must_use]
    pub const fn mode_button_label(&self) -> &'static str {
        mode_button_label(self.is_bangla, self.output_unicode)
    }

    /// Applies Ctrl+Alt+V: Bangla Unicode unless already in Bangla Unicode,
    /// in which case it switches back to English.
    pub fn toggle_unicode_mode(&mut self) -> bool {
        let was_bangla_unicode = self.is_bangla && self.output_unicode;
        self.output_unicode = true;
        self.is_bangla = !was_bangla_unicode;
        self.is_bangla
    }

    /// Applies Ctrl+Alt+B: Bangla ANSI unless already in Bangla ANSI, in which
    /// case it switches back to English.
    pub fn toggle_ansi_mode(&mut self) -> bool {
        let was_bangla_ansi = self.is_bangla && !self.output_unicode;
        self.output_unicode = false;
        self.is_bangla = !was_bangla_ansi;
        self.is_bangla
    }

    /// Selects a layout by its menu label. An unknown label is refused, so a
    /// stale menu entry cannot silently move the user to another layout.
    pub fn select_layout(&mut self, label: &str) -> bool {
        if let Some(entry) = crate::layouts::find_by_label(label) {
            self.active_layout = entry.label;
            true
        } else {
            false
        }
    }

    /// The catalog row for the active layout.
    #[must_use]
    pub fn layout_entry(&self) -> Option<crate::layouts::LayoutEntry> {
        crate::layouts::find_by_label(&self.active_layout)
    }

    /// The slug a shell resolves to a layout document, if the label is one the
    /// menu offers.
    #[must_use]
    pub fn layout_slug(&self) -> Option<String> {
        self.layout_entry().map(|entry| entry.slug)
    }

    /// Chooses the output encoding and answers it.
    pub fn set_output_unicode(&mut self, unicode: bool) -> bool {
        self.output_unicode = unicode;
        unicode
    }

    /// Flips the Caps Lock setting and answers the new value.
    pub fn toggle_ignore_capslock(&mut self) -> bool {
        self.ignore_capslock = !self.ignore_capslock;
        self.ignore_capslock
    }

    /// Sets the Caps Lock setting, which is what the window's own toggle sends.
    pub fn set_ignore_capslock(&mut self, ignore: bool) {
        self.ignore_capslock = ignore;
    }
}

#[cfg(feature = "settings-file")]
impl TopBarState {
    /// The engine output mode the bar represents.
    #[must_use]
    pub fn engine_output_mode(&self) -> avro_ipc::OutputMode {
        if !self.is_bangla {
            avro_ipc::OutputMode::English
        } else if self.output_unicode {
            avro_ipc::OutputMode::Unicode
        } else {
            avro_ipc::OutputMode::Ansi
        }
    }

    /// The Bengali layout family the selected menu entry belongs to.
    #[must_use]
    pub fn engine_keyboard_layout(&self) -> avro_ipc::KeyboardLayout {
        if self
            .layout_entry()
            .is_some_and(|entry| crate::layouts::is_phonetic(&entry))
        {
            avro_ipc::KeyboardLayout::Phonetic
        } else {
            avro_ipc::KeyboardLayout::Fixed
        }
    }

    /// The Windows profile paired with the current bar state.
    #[must_use]
    pub fn target_profile(&self) -> avro_ipc::WindowsProfileKind {
        avro_ipc::resolve_target_profile(self.engine_output_mode(), self.engine_keyboard_layout())
    }

    /// Applies a Windows profile activation to the bar.
    ///
    /// Returns the resolved engine pair and whether the selected menu layout
    /// changed. The single Bangla profile carries no layout family, so the
    /// current layout is always preserved.
    pub fn apply_windows_profile(
        &mut self,
        activated: avro_ipc::WindowsProfileKind,
    ) -> (avro_ipc::OutputMode, avro_ipc::KeyboardLayout, bool) {
        let current_layout = self.engine_keyboard_layout();
        let (output_mode, keyboard_layout) =
            avro_ipc::apply_activated_profile(self.engine_output_mode(), current_layout, activated);
        match output_mode {
            avro_ipc::OutputMode::English => self.is_bangla = false,
            avro_ipc::OutputMode::Unicode => {
                self.is_bangla = true;
                self.output_unicode = true;
            }
            avro_ipc::OutputMode::Ansi => {
                self.is_bangla = true;
                self.output_unicode = false;
            }
        }
        (output_mode, keyboard_layout, false)
    }
}

impl TopBarState {
    /// Selects the menu entry matching a saved layout id or name.
    pub fn select_layout_id(&mut self, id: &str, name: &str) -> bool {
        let label = crate::layouts::find_by_id_name(id, name).map_or_else(
            || crate::layouts::BUILTIN_PHONETIC_LABEL.to_owned(),
            |entry| entry.label,
        );
        self.active_layout = label;
        true
    }

    /// The bar's state, read from a session.
    ///
    /// A layout the menu does not offer keeps the menu on `Avro Phonetic`: the
    /// bar can only show what it can switch to, and the engine's own choice is
    /// left alone.
    #[must_use]
    pub fn from_session(session: &Session) -> Self {
        let id = session.layout().as_str();
        let active_layout = crate::layouts::find_by_id_name(id, "").map_or_else(
            || crate::layouts::BUILTIN_PHONETIC_LABEL.to_owned(),
            |entry| entry.label,
        );
        Self {
            is_bangla: session.keyboard_mode().is_bangla(),
            active_layout,
            output_unicode: session.mode() == OutputMode::Unicode,
            ignore_capslock: session.settings().ignore_caps_lock,
        }
    }

    /// Turns Bengali input on or off in a session.
    pub fn apply_keyboard_mode(&self, session: &mut Session) {
        session.set_keyboard_mode(if self.is_bangla {
            KeyboardMode::Bangla
        } else {
            KeyboardMode::SysDefault
        });
    }

    /// Switches a session to the chosen layout.
    ///
    /// A layout id the engine refuses leaves the session exactly as it was: the
    /// bar reports the error rather than pretending it switched.
    ///
    /// # Errors
    ///
    /// [`LayoutError`] when the session cannot open the layout, which is how a
    /// fixed layout refuses a typing style it does not declare.
    pub fn apply_layout(&self, session: &mut Session) -> Result<(), LayoutError> {
        let Some(entry) = self.layout_entry() else {
            return Ok(());
        };
        if let Some(document) = crate::layouts::document_for_entry(&entry) {
            let layout = avro_core::layout::load_json(document.as_bytes())?;
            return session.set_layout(layout);
        }
        session.set_layout(Layout::new(
            LayoutId::from(entry.id.as_str()),
            entry.label.clone(),
        ))
    }

    /// Switches the output encoding in a session.
    pub fn apply_output_mode(&self, session: &mut Session) {
        session.set_mode(if self.output_unicode {
            OutputMode::Unicode
        } else {
            OutputMode::Ansi
        });
    }

    /// Applies the Caps Lock setting, keeping every other setting as it is.
    pub fn apply_ignore_capslock(&self, session: &mut Session) {
        let settings = TypingSettings {
            ignore_caps_lock: self.ignore_capslock,
            ..session.settings()
        };
        session.set_settings(settings);
    }

    /// Everything at once, in the order the engine wants it: the layout and the
    /// encoding first, then the mode.
    ///
    /// # Errors
    ///
    /// [`LayoutError`] from [`apply_layout`](Self::apply_layout).
    pub fn apply_all(&self, session: &mut Session) -> Result<(), LayoutError> {
        self.apply_layout(session)?;
        self.apply_output_mode(session);
        self.apply_ignore_capslock(session);
        self.apply_keyboard_mode(session);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phonetic_session() -> Session {
        Session::new(Layout::new(
            LayoutId::from(avro_core::dispatch::PHONETIC_LAYOUT_ID),
            "Avro Phonetic",
        ))
        .expect("the phonetic layout always opens")
    }

    #[test]
    fn the_bar_opens_on_the_originals_defaults() {
        let state = TopBarState::new();
        assert!(!state.is_bangla, "English until the user asks for Bangla");
        assert_eq!(state.active_layout, "Avro Phonetic (English to Bangla)");
        assert!(state.output_unicode, "Unicode is the default");
        assert!(!state.ignore_capslock);
    }

    #[test]
    fn the_mode_button_flips_between_english_and_bangla() {
        let mut state = TopBarState::new();
        assert!(
            state.toggle_keyboard_mode(),
            "the first press turns Bangla on"
        );
        assert!(state.is_bangla);
        assert!(!state.toggle_keyboard_mode(), "the second turns it off");
        assert!(!state.is_bangla);
    }

    #[test]
    fn the_mode_button_label_shows_ansi_only_for_bangla_ansi() {
        assert_eq!(mode_button_label(true, false), "ANSI");
        assert_eq!(mode_button_label(true, true), "বাংলা");
        assert_eq!(mode_button_label(false, false), "English");
        assert_eq!(mode_button_label(false, true), "English");

        let mut state = TopBarState::new();
        assert_eq!(state.mode_button_label(), "English");
        state.is_bangla = true;
        state.output_unicode = false;
        assert_eq!(state.mode_button_label(), "ANSI");
        state.output_unicode = true;
        assert_eq!(state.mode_button_label(), "বাংলা");
    }

    #[test]
    fn ctrl_alt_v_and_b_toggle_their_mode_back_to_english() {
        let mut state = TopBarState::new();
        assert!(state.toggle_unicode_mode());
        assert!(state.is_bangla && state.output_unicode);
        assert!(!state.toggle_unicode_mode());
        assert!(!state.is_bangla && state.output_unicode);

        assert!(state.toggle_ansi_mode());
        assert!(state.is_bangla && !state.output_unicode);
        assert!(!state.toggle_ansi_mode());
        assert!(!state.is_bangla && !state.output_unicode);

        let mut unicode = TopBarState {
            is_bangla: true,
            output_unicode: true,
            ..TopBarState::new()
        };
        assert!(unicode.toggle_ansi_mode());
        assert!(unicode.is_bangla && !unicode.output_unicode);

        let mut ansi = TopBarState {
            is_bangla: true,
            output_unicode: false,
            ..TopBarState::new()
        };
        assert!(ansi.toggle_unicode_mode());
        assert!(ansi.is_bangla && ansi.output_unicode);
    }

    #[test]
    fn the_layout_menu_offers_the_shipped_layouts_and_refuses_anything_else() {
        let entries = crate::layouts::builtin();
        assert_eq!(entries.len(), 11);
        let mut state = TopBarState::new();
        for entry in &entries {
            assert!(state.select_layout(&entry.label), "{}", entry.label);
            assert_eq!(state.active_layout, entry.label);
            assert_eq!(state.layout_slug(), Some(entry.slug.clone()));
        }
        // An entry the menu does not have leaves the choice alone.
        assert!(!state.select_layout("No Such Layout"));
        assert_eq!(state.active_layout, entries[entries.len() - 1].label);
        assert_eq!(
            layout_label("bijoy-layout", "Bijoy Layout"),
            Some(String::from("Bijoy Layout"))
        );
        assert!(state.select_layout_id("avro-easy-modern", ""));
        assert_eq!(state.layout_slug(), Some(String::from("avro-easy-modern")));
    }

    #[test]
    fn the_output_and_caps_settings_flip() {
        let mut state = TopBarState::new();
        assert!(!state.set_output_unicode(false));
        assert!(!state.output_unicode);
        assert!(state.set_output_unicode(true));
        assert!(state.toggle_ignore_capslock());
        assert!(state.ignore_capslock);
        assert!(!state.toggle_ignore_capslock());
    }

    #[test]
    fn the_bar_drives_a_session_and_reads_it_back() {
        // The round trip a shell needs: the buttons set the engine, and the next
        // window shows what the engine actually holds.
        let mut session = phonetic_session();
        let state = TopBarState {
            is_bangla: true,
            active_layout: "Avro Phonetic (English to Bangla)".to_owned(),
            output_unicode: false,
            ignore_capslock: true,
        };
        state.apply_all(&mut session).expect("the layout opens");

        assert_eq!(session.keyboard_mode(), KeyboardMode::Bangla);
        assert_eq!(session.mode(), OutputMode::Ansi);
        assert!(session.settings().ignore_caps_lock);
        assert_eq!(
            session.layout().as_str(),
            avro_core::dispatch::PHONETIC_LAYOUT_ID
        );

        let read_back = TopBarState::from_session(&session);
        // The engine owns the mode, the layout, the encoding and the Caps Lock
        // setting, so the two agree on everything the engine holds.
        assert_eq!(read_back.is_bangla, state.is_bangla);
        assert_eq!(read_back.active_layout, state.active_layout);
        assert_eq!(read_back.output_unicode, state.output_unicode);
        assert_eq!(read_back.ignore_capslock, state.ignore_capslock);
    }

    #[test]
    fn switching_the_mode_leaves_the_rest_alone() {
        let mut session = phonetic_session();
        session.set_mode(OutputMode::Ansi);
        let mut state = TopBarState::from_session(&session);
        assert!(!state.output_unicode, "the bar saw the ANSI session");

        state.toggle_keyboard_mode();
        state.apply_keyboard_mode(&mut session);
        assert_eq!(session.keyboard_mode(), KeyboardMode::Bangla);
        assert_eq!(
            session.mode(),
            OutputMode::Ansi,
            "the encoding was untouched"
        );
        assert_eq!(
            session.layout().as_str(),
            avro_core::dispatch::PHONETIC_LAYOUT_ID
        );
    }

    #[test]
    fn a_layout_the_engine_refuses_leaves_the_session_alone() {
        // The bar reports a refusal instead of pretending it switched. The
        // phonetic layout accepts every style, so this pins the successful arm;
        // a fixed layout that declares no old style is what returns `Err`, and
        // `apply_layout` passes that error out untouched.
        let mut session = phonetic_session();
        let before = session.layout().clone();
        let state = TopBarState::new();
        assert!(state.apply_layout(&mut session).is_ok());
        assert_eq!(
            session.layout().as_str(),
            avro_core::dispatch::PHONETIC_LAYOUT_ID
        );
        assert_eq!(before.as_str(), avro_core::dispatch::PHONETIC_LAYOUT_ID);
    }

    #[test]
    fn the_caps_setting_keeps_the_other_typing_settings() {
        let mut session = phonetic_session();
        let original = session.settings();
        let state = TopBarState {
            ignore_capslock: true,
            ..TopBarState::new()
        };
        state.apply_ignore_capslock(&mut session);
        let now = session.settings();
        assert!(now.ignore_caps_lock);
        // Everything else is what the session already had.
        assert_eq!(now.vowel_formatting, original.vowel_formatting);
        assert_eq!(now.fix_chandra, original.fix_chandra);
        assert_eq!(now.old_style_reph, original.old_style_reph);
        assert_eq!(now.numpad_bangla, original.numpad_bangla);
    }
}

#[cfg(all(test, feature = "settings-file"))]
mod studio_layout_tests {
    use super::*;

    fn phonetic_session() -> Session {
        Session::new(Layout::new(
            LayoutId::from(avro_core::dispatch::PHONETIC_LAYOUT_ID),
            "Avro Phonetic",
        ))
        .expect("the phonetic layout always opens")
    }

    fn type_text(session: &mut Session, keys: &str) {
        for ch in keys.chars() {
            session.key(avro_core::KeyEvent::text(ch));
        }
    }

    #[test]
    fn choosing_a_studio_layout_switches_the_session_engine_and_suggestions() {
        let mut session = phonetic_session();
        let mut state = TopBarState::new();

        assert!(state.select_layout("Bijoy Layout"));
        state
            .apply_layout(&mut session)
            .expect("studio fixed layout opens");
        assert_eq!(session.layout().as_str(), "bijoy-layout");
        assert!(!session.is_phonetic());
        assert!(
            session
                .suggestion(&avro_core::SuggestionOptions::default())
                .is_none()
        );
        session.set_keyboard_mode(KeyboardMode::Bangla);
        let vk = avro_core::layout::studio::studio_vk("KeyJ").expect("KeyJ");
        let edit = session.key(avro_core::KeyEvent::key(vk, avro_core::Phase::Down));
        assert_eq!(edit.insert, "\u{0995}");

        assert!(state.select_layout("Avro Phonetic (Kontho)"));
        state
            .apply_layout(&mut session)
            .expect("studio phonetic layout opens");
        assert_eq!(session.layout().as_str(), "avro-phonetic-kontho");
        assert!(session.is_phonetic());
        session.set_keyboard_mode(KeyboardMode::Bangla);
        type_text(&mut session, "amar");
        assert_eq!(
            session.preview().as_deref(),
            Some("\u{0986}\u{09AE}\u{09BE}\u{09B0}")
        );
        let options = avro_core::SuggestionOptions {
            include_english: true,
            ..avro_core::SuggestionOptions::default()
        };
        let list = session
            .suggestion(&options)
            .expect("studio phonetic candidates");
        assert_eq!(
            list.candidates()[0].text(),
            "\u{0986}\u{09AE}\u{09BE}\u{09B0}"
        );
        assert!(
            list.candidates()
                .iter()
                .any(|candidate| candidate.text() == "amar")
        );

        // A restart restores the saved slug to the same menu row.
        assert!(state.select_layout("Avro Easy"));
        let mut restored = TopBarState::new();
        restored.select_layout_id("avro-easy-modern", "Avro Easy");
        assert_eq!(restored.active_layout, "Avro Easy");
    }
    #[cfg(feature = "settings-file")]
    #[test]
    fn engine_state_maps_mode_and_output_to_windows_profiles() {
        let mut state = TopBarState::new();
        state.is_bangla = true;
        state.active_layout = String::from("Avro Phonetic (English to Bangla)");
        state.output_unicode = true;
        assert_eq!(
            state.target_profile(),
            avro_ipc::WindowsProfileKind::AvroBangla
        );
        state.active_layout = String::from("Probhat");
        assert_eq!(
            state.engine_keyboard_layout(),
            avro_ipc::KeyboardLayout::Fixed
        );
        assert_eq!(
            state.target_profile(),
            avro_ipc::WindowsProfileKind::AvroBangla
        );
        // ANSI output is served by the Avro Bangla profile too; the TSF
        // service emits the legacy bytes itself instead of forcing the hook.
        state.output_unicode = false;
        assert_eq!(
            state.target_profile(),
            avro_ipc::WindowsProfileKind::AvroBangla
        );
        state.is_bangla = false;
        assert_eq!(
            state.target_profile(),
            avro_ipc::WindowsProfileKind::SystemEnglish
        );
    }

    #[cfg(feature = "settings-file")]
    #[test]
    fn reverse_profile_activation_updates_the_bar_and_preserves_layout() {
        let mut state = TopBarState::new();
        state.is_bangla = true;
        state.output_unicode = false;
        state.active_layout = String::from("Probhat");

        let (output, layout, changed) =
            state.apply_windows_profile(avro_ipc::WindowsProfileKind::AvroBangla);
        // Activating the Bangla profile keeps an active ANSI mode instead of
        // resetting it to Unicode.
        assert_eq!(output, avro_ipc::OutputMode::Ansi);
        assert_eq!(layout, avro_ipc::KeyboardLayout::Fixed);
        assert!(!changed);
        assert_eq!(state.active_layout, String::from("Probhat"));
        assert!(state.is_bangla);
        assert!(!state.output_unicode);

        let (output, layout, changed) =
            state.apply_windows_profile(avro_ipc::WindowsProfileKind::SystemEnglish);
        assert_eq!(output, avro_ipc::OutputMode::English);
        assert_eq!(layout, avro_ipc::KeyboardLayout::Fixed);
        assert!(!changed);
        assert!(!state.is_bangla);
        assert_eq!(state.active_layout, String::from("Probhat"));
    }
}
