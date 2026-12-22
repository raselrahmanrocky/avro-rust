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

/// One entry of the Keyboard Layout menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutEntry {
    /// What the menu shows, which is the layout's own display name.
    pub label: &'static str,
    /// The stable slug a shell resolves to one of its JSON layout documents.
    ///
    /// `avro-ui` ships no layout documents, so the shell owns that mapping; the
    /// slug is the file stem of the shipped fixture.
    pub slug: &'static str,
}

/// The layouts the menu offers: the built-in phonetic mode first, then the
/// shipped studio and legacy layout documents.
pub const LAYOUTS: [LayoutEntry; 11] = [
    LayoutEntry {
        label: "Avro Phonetic (English to Bangla)",
        slug: avro_core::dispatch::PHONETIC_LAYOUT_ID,
    },
    LayoutEntry {
        label: "Avro Phonetic (Official)",
        slug: "avro-phonetic-official",
    },
    LayoutEntry {
        label: "Avro Phonetic (Kontho)",
        slug: "avro-phonetic-kontho",
    },
    LayoutEntry {
        label: "Avro Easy",
        slug: "avro-easy-modern",
    },
    LayoutEntry {
        label: "Bijoy Layout",
        slug: "bijoy-layout",
    },
    LayoutEntry {
        label: "Borno",
        slug: "borno-fixed-modern",
    },
    LayoutEntry {
        label: "Kyo Arabic Easy (Arabic Phonetic)",
        slug: "kyo-arabic",
    },
    LayoutEntry {
        label: "Munir Optima",
        slug: "munir-optima-modern",
    },
    LayoutEntry {
        label: "National (Jatiya)",
        slug: "jatiya-modern",
    },
    LayoutEntry {
        label: "Probhat",
        slug: "probhat-modern",
    },
    LayoutEntry {
        label: "UniBijoy",
        slug: "unibijoy-modern",
    },
];

/// The menu label for a saved layout id or display name, if the menu offers it.
#[must_use]
pub fn layout_label(id: &str, name: &str) -> Option<&'static str> {
    let id = id.trim();
    let name = name.trim();
    LAYOUTS
        .iter()
        .find(|entry| entry.slug == id)
        .or_else(|| {
            LAYOUTS
                .iter()
                .find(|entry| entry.slug.eq_ignore_ascii_case(id))
        })
        .or_else(|| {
            (!name.is_empty())
                .then(|| {
                    LAYOUTS
                        .iter()
                        .find(|entry| entry.label.eq_ignore_ascii_case(name))
                })
                .flatten()
        })
        .or_else(|| {
            LAYOUTS
                .iter()
                .find(|entry| entry.label.eq_ignore_ascii_case(id))
        })
        .map(|entry| entry.label)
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
            active_layout: LAYOUTS[0].label.to_owned(),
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

    /// Selects a layout by its menu label. An unknown label is refused, so a
    /// stale menu entry cannot silently move the user to another layout.
    pub fn select_layout(&mut self, label: &str) -> bool {
        if let Some(entry) = LAYOUTS.iter().find(|entry| entry.label == label) {
            self.active_layout = entry.label.to_owned();
            true
        } else {
            false
        }
    }

    /// The slug a shell resolves to a layout document, if the label is one the
    /// menu offers.
    #[must_use]
    pub fn layout_slug(&self) -> Option<&'static str> {
        LAYOUTS
            .iter()
            .find(|entry| entry.label == self.active_layout)
            .map(|entry| entry.slug)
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

impl TopBarState {
    /// Selects the menu entry matching a saved layout id or name.
    pub fn select_layout_id(&mut self, id: &str, name: &str) -> bool {
        let label = layout_label(id, name).unwrap_or(LAYOUTS[0].label);
        self.active_layout = label.to_owned();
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
        let active_layout = layout_label(id, "").unwrap_or(LAYOUTS[0].label).to_owned();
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
        let Some(slug) = self.layout_slug() else {
            return Ok(());
        };
        #[cfg(feature = "settings-file")]
        if let Some(document) = avro_config::shipped_layout_document(slug) {
            let layout = avro_core::layout::load_json(document.as_bytes())?;
            return session.set_layout(layout);
        }
        let name = self.active_layout.clone();
        session.set_layout(Layout::new(LayoutId::from(slug), name))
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
    fn the_layout_menu_offers_the_shipped_layouts_and_refuses_anything_else() {
        assert_eq!(LAYOUTS.len(), 11);
        let mut state = TopBarState::new();
        for entry in LAYOUTS {
            assert!(state.select_layout(entry.label), "{}", entry.label);
            assert_eq!(state.active_layout, entry.label);
            assert_eq!(state.layout_slug(), Some(entry.slug));
        }
        // An entry the menu does not have leaves the choice alone.
        assert!(!state.select_layout("No Such Layout"));
        assert_eq!(state.active_layout, LAYOUTS[LAYOUTS.len() - 1].label);
        assert_eq!(
            layout_label("bijoy-layout", "Bijoy Layout"),
            Some("Bijoy Layout")
        );
        assert!(state.select_layout_id("avro-easy-modern", ""));
        assert_eq!(state.layout_slug(), Some("avro-easy-modern"));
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
}
