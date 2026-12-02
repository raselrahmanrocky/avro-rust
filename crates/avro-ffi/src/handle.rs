//! The opaque engine handle and its safe operations.
//!
//! Everything here is safe Rust: the pointer that crosses the ABI is turned
//! into a `&mut EngineHandle` by the wrappers in `lib.rs`, and this module
//! never sees a raw pointer.

use avro_core::{AnsiMapping, Edit, KeyEvent, Session, TypingSettings};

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
    /// [`avro_status::LAYOUT`] for an invalid XML document, or one this build
    /// cannot open (the phonetic layout has no engine yet).
    pub fn new(layout_xml: &str, style: avro_style, app_id: &str) -> Result<Self, avro_status> {
        let parsed = avro_core::layout::avrolayout::parse(layout_xml)
            .map_err(|_| avro_status::LAYOUT)?
            .layout;
        let layout = crate::convert::session_layout(parsed, app_id)?;
        let session =
            Session::in_style(layout, style.to_core()).map_err(crate::convert::layout_status)?;
        Ok(Self { session })
    }

    /// Handles one key.
    pub fn key(&mut self, event: avro_key_event) -> Result<avro_edit, avro_status> {
        let event: KeyEvent = event.to_core()?;
        let edit: Edit = self.session.key(event);
        avro_edit::from_core(&edit)
    }

    /// Forgets the word in progress.
    pub fn reset(&mut self) {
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
