//! C types to engine types, with the range checks the boundary owes a caller.

use avro_core::dispatch::KeyboardMode;
use avro_core::layout::Layout;
use avro_core::{
    Edit, KeyEvent, LayoutError, Modifiers, OutputMode, Phase, Session, TypingSettings,
};

use crate::{
    INSERT_CAP, avro_edit, avro_key_event, avro_keyboard_mode, avro_output_mode, avro_settings,
    avro_status, avro_style, avro_suggestion_options,
};

/// Reads a `*(const u8, len)` pair as UTF-8.
///
/// A NULL pointer with a zero length is an empty string, which is how an
/// optional C string is written; a NULL pointer with a length is a bug.
///
/// # Safety
///
/// `ptr` must be valid for `len` bytes reads, or NULL with `len == 0`.
pub unsafe fn text<'a>(ptr: *const u8, len: usize) -> Result<&'a str, avro_status> {
    if ptr.is_null() {
        return if len == 0 {
            Ok("")
        } else {
            Err(avro_status::NULL)
        };
    }
    if len == 0 {
        return Ok("");
    }
    // SAFETY: the caller guarantees `len` readable bytes.
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    core::str::from_utf8(bytes).map_err(|_| avro_status::BAD_UTF8)
}

/// A non-zero byte is true.
pub const fn flag(value: u8) -> bool {
    value != 0
}

impl avro_style {
    /// The engine's typing style.
    #[must_use]
    pub const fn to_core(self) -> avro_core::TypingStyle {
        match self {
            Self::MODERN => avro_core::TypingStyle::Modern,
            Self::OLD => avro_core::TypingStyle::Old,
        }
    }

    /// From the engine's typing style.
    #[must_use]
    pub const fn from_core(style: avro_core::TypingStyle) -> Self {
        match style {
            avro_core::TypingStyle::Modern => Self::MODERN,
            avro_core::TypingStyle::Old => Self::OLD,
        }
    }

    /// Parses a C `int`, so an out-of-range value is refused rather than
    /// silently read as modern style.
    pub const fn parse(raw: i32) -> Result<Self, avro_status> {
        match raw {
            0 => Ok(Self::MODERN),
            1 => Ok(Self::OLD),
            _ => Err(avro_status::BAD_ARGUMENT),
        }
    }
}

impl avro_output_mode {
    /// The engine's output mode.
    #[must_use]
    pub const fn to_core(self) -> OutputMode {
        match self {
            Self::UNICODE => OutputMode::Unicode,
            Self::ANSI => OutputMode::Ansi,
        }
    }

    /// From the engine's output mode.
    #[must_use]
    pub const fn from_core(mode: OutputMode) -> Self {
        match mode {
            OutputMode::Unicode => Self::UNICODE,
            OutputMode::Ansi => Self::ANSI,
        }
    }
}

impl avro_keyboard_mode {
    /// The engine's on/off mode.
    #[must_use]
    pub const fn to_core(self) -> KeyboardMode {
        match self {
            Self::SYS_DEFAULT => KeyboardMode::SysDefault,
            Self::BANGLA => KeyboardMode::Bangla,
        }
    }

    /// From the engine's on/off mode.
    #[must_use]
    pub const fn from_core(mode: KeyboardMode) -> Self {
        match mode {
            KeyboardMode::SysDefault => Self::SYS_DEFAULT,
            KeyboardMode::Bangla => Self::BANGLA,
        }
    }
}

impl avro_key_event {
    /// The engine's key event.
    ///
    /// `0` in `ch` means "no character", never U+0000: the shell reports a
    /// typed NUL through `vk`/the host, not through this field.
    ///
    /// # Errors
    ///
    /// [`avro_status::BAD_ARGUMENT`] when `ch` is not a Unicode scalar value.
    pub fn to_core(self) -> Result<KeyEvent, avro_status> {
        let ch = if self.ch == 0 {
            None
        } else {
            Some(char::from_u32(self.ch).ok_or(avro_status::BAD_ARGUMENT)?)
        };
        let phase = match self.phase {
            0 => Phase::Down,
            1 => Phase::Up,
            2 => Phase::Test,
            _ => return Err(avro_status::BAD_ARGUMENT),
        };
        Ok(KeyEvent {
            vk: self.vk,
            ch,
            modifiers: Modifiers {
                shift: flag(self.shift),
                ctrl: flag(self.ctrl),
                alt: flag(self.alt),
                win: flag(self.win),
                caps_lock: flag(self.caps_lock),
            },
            phase,
        })
    }
}

impl avro_suggestion_options {
    /// The engine's options.
    ///
    /// # Errors
    ///
    /// [`avro_status::BAD_ARGUMENT`] when `size` or `abi_version` does not
    /// match this library's.
    pub fn to_core(self) -> Result<avro_core::SuggestionOptions<'static>, avro_status> {
        if self.size != core::mem::size_of::<Self>() as u32
            || self.abi_version != crate::ABI_VERSION
        {
            return Err(avro_status::BAD_ARGUMENT);
        }
        Ok(avro_core::SuggestionOptions {
            include_english: flag(self.include_english),
            include_emoji: !flag(self.no_emoji),
            include_dictionary: true,
            phonetic_first: flag(self.phonetic_first),
            limit: usize::try_from(self.limit).unwrap_or(usize::MAX).max(1),
            autocorrect: None,
            picks: None,
            // The engine handle passes its own learned store to
            // `Session::suggestion`, which fills this in; the C options struct
            // has no pointer to one (R-D44).
            learned: None,
        })
    }
}

impl avro_settings {
    /// The engine's settings.
    ///
    /// # Errors
    ///
    /// [`avro_status::BAD_ARGUMENT`] when `size` or `abi_version` does not
    /// match this library's.
    pub fn to_core(self) -> Result<TypingSettings, avro_status> {
        if self.size != core::mem::size_of::<Self>() as u32
            || self.abi_version != crate::ABI_VERSION
        {
            return Err(avro_status::BAD_ARGUMENT);
        }
        Ok(TypingSettings {
            vowel_formatting: flag(self.vowel_formatting),
            fix_chandra: flag(self.fix_chandra),
            old_style_reph: flag(self.old_style_reph),
            numpad_bangla: flag(self.numpad_bangla),
            ignore_caps_lock: flag(self.ignore_caps_lock),
        })
    }

    /// The C shape of the engine's settings, with the version fields filled.
    #[must_use]
    pub fn from_core(settings: TypingSettings) -> Self {
        Self {
            vowel_formatting: u8::from(settings.vowel_formatting),
            fix_chandra: u8::from(settings.fix_chandra),
            old_style_reph: u8::from(settings.old_style_reph),
            numpad_bangla: u8::from(settings.numpad_bangla),
            ignore_caps_lock: u8::from(settings.ignore_caps_lock),
            ..Self::default()
        }
    }
}

impl avro_edit {
    /// The C shape of one engine edit.
    ///
    /// # Errors
    ///
    /// [`avro_status::EDIT_OVERFLOW`] when the insert is longer than
    /// [`INSERT_CAP`]; the returned edit is the empty one, so a shell never
    /// writes half a word.
    pub fn from_core(edit: &Edit) -> Result<Self, avro_status> {
        let mut out = Self {
            erase: edit.erase,
            commit: u8::from(edit.commit),
            composing: u8::from(edit.composing),
            swallow: u8::from(edit.swallow),
            ..Self::default()
        };
        if edit.insert.is_empty() {
            return Ok(out);
        }
        let bytes = edit.insert.as_bytes();
        if bytes.len() > INSERT_CAP {
            return Err(avro_status::EDIT_OVERFLOW);
        }
        out.insert[..bytes.len()].copy_from_slice(bytes);
        out.insert_len = bytes.len() as u32;
        out.has_insert = 1;
        Ok(out)
    }
}

/// The layout a shell asked for, under the id it asked for.
///
/// A document reads its id from its own name; a shell that shows a layout
/// under a different id (the corpus calls `national-jatiya` `avro-jatiyo`)
/// passes that id and gets it back from `avro_engine_layout_id`.
///
/// # Errors
///
/// [`avro_status::LAYOUT`] when `Session` refuses the document: a style the
/// document does not declare.
pub fn session_layout(layout: Layout, app_id: &str) -> Result<Layout, avro_status> {
    let layout = if app_id.is_empty() {
        layout
    } else {
        Layout {
            id: avro_core::LayoutId::from(app_id),
            ..layout
        }
    };
    Session::new(layout.clone())
        .map(|_| layout)
        .map_err(layout_status)
}

/// The status a refusal becomes on the C side.
///
/// Every `LayoutError` says the same thing to a shell: this document cannot be
/// typed on. A shell that wants the reason reads the message from the caller's
/// own validation; the engine has none to give.
pub fn layout_status(_error: LayoutError) -> avro_status {
    avro_status::LAYOUT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_carries_the_modifiers_and_the_phase() {
        let event = avro_key_event {
            vk: 0x4A,
            ch: u32::from('ক'),
            shift: 1,
            alt: 1,
            ctrl: 1,
            phase: 2,
            ..avro_key_event::default()
        };
        let core = event.to_core().expect("a valid event");
        assert_eq!(core.vk, 0x4A);
        assert_eq!(core.ch, Some('ক'));
        assert!(core.modifiers.shift && core.modifiers.alt && core.modifiers.ctrl);
        assert!(!core.modifiers.win && !core.modifiers.caps_lock);
        assert_eq!(core.phase, Phase::Test);
    }

    #[test]
    fn a_zero_character_means_no_character() {
        assert_eq!(avro_key_event::default().to_core().expect("valid").ch, None);
    }

    #[test]
    fn a_surrogate_and_an_unknown_phase_are_refused() {
        let surrogate = avro_key_event {
            ch: 0xD800,
            ..avro_key_event::default()
        };
        assert_eq!(surrogate.to_core(), Err(avro_status::BAD_ARGUMENT));
        let phase = avro_key_event {
            phase: 3,
            ..avro_key_event::default()
        };
        assert_eq!(phase.to_core(), Err(avro_status::BAD_ARGUMENT));
    }

    #[test]
    fn settings_and_enums_round_trip() {
        let settings = TypingSettings {
            numpad_bangla: false,
            ignore_caps_lock: true,
            ..TypingSettings::default()
        };
        let c = avro_settings::from_core(settings);
        assert_eq!(c.size, core::mem::size_of::<avro_settings>() as u32);
        assert_eq!(c.abi_version, crate::ABI_VERSION);
        assert_eq!(c.to_core(), Ok(settings));
        assert_eq!(avro_style::parse(0), Ok(avro_style::MODERN));
        assert_eq!(avro_style::parse(1), Ok(avro_style::OLD));
        assert_eq!(avro_style::parse(2), Err(avro_status::BAD_ARGUMENT));
        assert_eq!(
            avro_style::from_core(avro_core::TypingStyle::Old),
            avro_style::OLD
        );
        assert_eq!(
            avro_output_mode::from_core(OutputMode::Ansi),
            avro_output_mode::ANSI
        );
        assert_eq!(
            avro_keyboard_mode::from_core(KeyboardMode::Bangla),
            avro_keyboard_mode::BANGLA
        );
    }

    #[test]
    fn a_settings_struct_from_another_version_is_refused() {
        let stale = avro_settings {
            abi_version: crate::ABI_VERSION + 1,
            ..avro_settings::default()
        };
        assert_eq!(stale.to_core(), Err(avro_status::BAD_ARGUMENT));
        let resized = avro_settings {
            size: core::mem::size_of::<avro_settings>() as u32 + 4,
            ..avro_settings::default()
        };
        assert_eq!(resized.to_core(), Err(avro_status::BAD_ARGUMENT));
    }

    #[test]
    fn an_edit_round_trips_its_text() {
        let edit = Edit::replace(2, "কলম").committing();
        let c = avro_edit::from_core(&edit).expect("fits");
        assert_eq!(c.erase, 2);
        assert_eq!(c.has_insert, 1);
        assert_eq!(&c.insert[..c.insert_len as usize], "কলম".as_bytes());
        assert_eq!(c.insert[c.insert_len as usize], 0, "NUL-terminated");
        assert_eq!(c.commit, 1);
        assert_eq!(c.composing, 0);
        assert_eq!(c.swallow, 1);
    }

    #[test]
    fn an_edit_that_does_not_fit_is_reported_empty() {
        let long = "ক".repeat(INSERT_CAP);
        assert_eq!(
            avro_edit::from_core(&Edit::append(long)),
            Err(avro_status::EDIT_OVERFLOW)
        );
    }

    #[test]
    fn text_pairs_follow_the_c_convention() {
        let bytes = "কলম".as_bytes();
        // SAFETY: the pointer and the length come from the same slice.
        let read = unsafe { text(bytes.as_ptr(), bytes.len()) }.expect("valid UTF-8");
        assert_eq!(read, "কলম");
        // SAFETY: a NULL pointer with length 0 is the empty string.
        assert_eq!(unsafe { text(core::ptr::null(), 0) }, Ok(""));
        // SAFETY: a NULL pointer with a length is refused before it is read.
        assert_eq!(
            unsafe { text(core::ptr::null(), 3) },
            Err(avro_status::NULL)
        );
        // SAFETY: `0xFF` is one readable byte.
        assert_eq!(
            unsafe { text([0xFFu8].as_ptr(), 1) },
            Err(avro_status::BAD_UTF8)
        );
    }
}
