//! The opaque engine handle and its safe operations.
//!
//! Everything here is safe Rust: the pointer that crosses the ABI is turned
//! into a `&mut EngineHandle` by the wrappers in `lib.rs`, and this module
//! never sees a raw pointer.

use avro_core::{
    AnsiMapping, Edit, KeyEvent, Session, Suggestion, SuggestionOptions, TypingSettings,
};

use crate::{
    avro_edit, avro_key_event, avro_keyboard_mode, avro_output_mode, avro_settings, avro_status,
    avro_style,
};

/// The engine a shell holds behind an opaque pointer.
///
/// It is `#[repr(C)]` and its name matches the `struct avro_engine` the header
/// forward-declares; the size is deliberately opaque to C.
#[repr(C)]
pub struct avro_engine {
    session: Session,
    /// The list `suggest` built last, kept so a candidate window can read its
    /// items one at a time. Every key or reset drops it: a list from before the
    /// last press would show words the buffer no longer has.
    candidates: Option<Suggestion>,
}

/// The safe half of `avro_engine`: one method per entry point that takes a
/// handle.
impl EngineHandle {
    /// Builds a handle from a layout document and the style to type it in.
    ///
    /// The id the shell passes (if any) replaces the document's own, so the
    /// shell sees the name it chose.
    ///
    /// # Errors
    ///
    /// [`avro_status::LAYOUT`] for an invalid XML document, or one `Session`
    /// cannot open in the style asked for.
    pub fn new(layout_xml: &str, style: avro_style, app_id: &str) -> Result<Self, avro_status> {
        let parsed = avro_core::layout::avrolayout::parse(layout_xml)
            .map_err(|_| avro_status::LAYOUT)?
            .layout;
        let layout = crate::convert::session_layout(parsed, app_id)?;
        let session =
            Session::in_style(layout, style.to_core()).map_err(crate::convert::layout_status)?;
        Ok(Self {
            session,
            candidates: None,
        })
    }

    /// Handles one key.
    pub fn key(&mut self, event: avro_key_event) -> Result<avro_edit, avro_status> {
        self.candidates = None;
        let event: KeyEvent = event.to_core()?;
        let edit: Edit = self.session.key(event);
        avro_edit::from_core(&edit)
    }

    /// Forgets the word in progress.
    pub fn reset(&mut self) {
        self.candidates = None;
        self.session.reset();
    }

    /// Switches the output encoding.
    pub fn set_mode(&mut self, mode: avro_output_mode) {
        self.session.set_mode(mode.to_core());
    }

    /// Switches the typing style.
    ///
    /// # Errors
    ///
    /// [`avro_status::LAYOUT`] when the layout does not declare `style`.
    pub fn set_style(&mut self, style: avro_style) -> Result<(), avro_status> {
        self.session
            .set_style(style.to_core())
            .map_err(crate::convert::layout_status)
    }

    /// Replaces the settings.
    ///
    /// # Errors
    ///
    /// [`avro_status::BAD_ARGUMENT`] when the struct's version fields do not
    /// match this library's.
    pub fn set_settings(&mut self, settings: avro_settings) -> Result<(), avro_status> {
        let settings: TypingSettings = settings.to_core()?;
        self.session.set_settings(settings);
        Ok(())
    }

    /// Turns Bengali input on or off.
    pub fn set_keyboard_mode(&mut self, mode: avro_keyboard_mode) {
        self.session.set_keyboard_mode(mode.to_core());
    }

    /// Replaces the ANSI mapping from the text of a mapping file.
    ///
    /// # Errors
    ///
    /// [`avro_status::MAPPING`] when the text is not a mapping file.
    pub fn set_ansi_mapping_json(&mut self, json: &str) -> Result<(), avro_status> {
        let mapping =
            avro_ansi::mapping::Mapping::from_json(json).map_err(|_| avro_status::MAPPING)?;
        self.session.set_ansi_mapping(AnsiMapping::new(mapping));
        Ok(())
    }

    /// Builds the candidate list for the word being typed and keeps it for
    /// the `candidate` and `phonetic` calls that follow.
    ///
    /// Returns the number of candidates and the selected index. A fixed
    /// layout has no list: both are zero.
    pub fn suggest(&mut self, options: &SuggestionOptions<'_>) -> (u32, u32) {
        self.candidates = self.session.suggestion(options);
        match &self.candidates {
            Some(list) => {
                let count = u32::try_from(list.len()).unwrap_or(u32::MAX);
                let selected = u32::try_from(list.selected()).unwrap_or(0);
                (count, selected)
            }
            None => (0, 0),
        }
    }

    /// The candidate at `index` from the list `suggest` built.
    #[must_use]
    pub fn candidate(&self, index: u32) -> Option<&str> {
        let index = usize::try_from(index).ok()?;
        self.candidates
            .as_ref()?
            .candidates()
            .get(index)
            .map(avro_core::Candidate::text)
    }

    /// The transliteration the list was built around.
    #[must_use]
    pub fn phonetic(&self) -> &str {
        self.candidates
            .as_ref()
            .map_or("", avro_core::Suggestion::phonetic)
    }

    /// Records a committed candidate against the keys typed so far (R-D44).
    ///
    /// Answers whether the store changed: a fixed layout keeps no key buffer, so
    /// it records nothing here and a host uses [`learn_for`](Self::learn_for)
    /// with the prefix it remembers.
    pub fn learn(&mut self, word: &str) -> bool {
        self.session.learn(word)
    }

    /// Records a committed candidate against an explicit prefix.
    pub fn learn_for(&mut self, keys: &str, word: &str) -> bool {
        self.session.learn_for(keys, word)
    }

    /// The learned store as JSON, which is what a host writes to disk.
    #[must_use]
    pub fn learned_json(&self) -> String {
        self.session.learned_json()
    }

    /// Replaces the learned store from JSON. Answers whether it parsed; a
    /// refused file leaves the previous store in place.
    pub fn load_learned_json(&mut self, json: &str) -> bool {
        self.session.load_learned_json(json)
    }

    /// The output encoding.
    #[must_use]
    pub fn mode(&self) -> avro_output_mode {
        avro_output_mode::from_core(self.session.mode())
    }

    /// The typing style.
    #[must_use]
    pub fn style(&self) -> avro_style {
        avro_style::from_core(self.session.style())
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> avro_settings {
        avro_settings::from_core(self.session.settings())
    }

    /// The keyboard mode.
    #[must_use]
    pub fn keyboard_mode(&self) -> avro_keyboard_mode {
        avro_keyboard_mode::from_core(self.session.keyboard_mode())
    }

    /// The layout id.
    #[must_use]
    pub fn layout_id(&self) -> &str {
        self.session.layout().as_str()
    }

    /// The session behind the handle, for tests that need the engine's own
    /// types rather than the C ones.
    #[cfg(test)]
    pub fn session(&self) -> &Session {
        &self.session
    }
}

/// The handle a shell holds, in the type this crate uses for it.
pub type EngineHandle = avro_engine;
