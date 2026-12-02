//! C ABI surface (plan Appendix A, work package WP-02).
//!
//! A shell holds one opaque `avro_engine *` and hands it key events; every
//! call returns an [`avro_status`] and writes its result through an out
//! pointer. The header a C or Swift shell compiles against is
//! `crates/avro-ffi/c/avro.h`, and `c/tests/smoke.c` is compiled and run by
//! `tests/c_smoke.rs` against this library, so the two cannot drift.
//!
//! The rules that bind every entry point:
//!
//! * `extern "C"` and wrapped in `catch_unwind` — a panic becomes
//!   [`avro_status::PANIC`](avro_status::PANIC) and never unwinds into a host.
//! * No Rust type in a signature: no `String`, no `Vec`, no trait object. Text
//!   goes in as `*const u8` plus a length and comes back through a
//!   caller-owned buffer ([`avro_edit`]).
//! * The caller owns every buffer it passes in; this library never frees
//!   caller memory and never keeps a reference to it after the call.
//! * The layout document and the mapping file are handed over as **text**:
//!   this library does no I/O, so the shell reads the file.
//! * [`ABI_VERSION`] is checked by the shell at load; two versions can coexist
//!   in a process, but not on one handle.
//!
//! The safe half lives in [`handle`], [`convert`] and [`abi`]; the `#[unsafe(
//! no_mangle)]` wrappers at the bottom of this crate only do the pointer
//! checks and the `catch_unwind` around them.

#![allow(non_camel_case_types)]
#![deny(unsafe_op_in_unsafe_fn)]

/// The version of the C ABI described in plan Appendix A.
///
/// Bumped to 2 when the engine handle, key events and edits landed (1 was the
/// version probe alone), and to 3 when the candidate list did.
pub const ABI_VERSION: u32 = 3;

/// Capacity of [`avro_edit::insert`], in bytes, excluding the terminator.
pub const INSERT_CAP: usize = 2048;

/// The status every entry point returns. `OK` is `0` so `if (!status)` reads
/// naturally in C.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum avro_status {
    /// The call succeeded.
    #[default]
    OK = 0,
    /// A required pointer was NULL.
    NULL = 1,
    /// Text was not valid UTF-8.
    BAD_UTF8 = 2,
    /// An enum was out of range, or a struct's version fields mismatched.
    BAD_ARGUMENT = 3,
    /// The layout document was invalid, or names a layout this build cannot
    /// open in the style the shell asked for.
    LAYOUT = 4,
    /// The text was not a mapping file.
    MAPPING = 5,
    /// The engine panicked. The handle may be stale; the shell should reset it
    /// and carry on rather than abort the host.
    PANIC = 6,
    /// The replacement does not fit [`avro_edit::insert`]. It is reported as
    /// empty so a shell never writes half a word.
    EDIT_OVERFLOW = 7,
}

impl avro_status {
    /// The static name a C caller gets from `avro_status_name`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::OK => "ok",
            Self::NULL => "a required pointer was NULL",
            Self::BAD_UTF8 => "not valid UTF-8",
            Self::BAD_ARGUMENT => "bad argument",
            Self::LAYOUT => "the layout could not be opened",
            Self::MAPPING => "not a mapping file",
            Self::PANIC => "the engine panicked",
            Self::EDIT_OVERFLOW => "the edit does not fit the buffer",
        }
    }
}

/// Output encoding.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum avro_output_mode {
    /// Logical-order Unicode Bengali.
    #[default]
    UNICODE = 0,
    /// Legacy visual-order ANSI/Bijoy.
    ANSI = 1,
}

/// Typing style.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum avro_style {
    /// Modern style.
    #[default]
    MODERN = 0,
    /// Old style.
    OLD = 1,
}

/// Engine on/off (`enumMode`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum avro_keyboard_mode {
    /// The host types; the engine passes every key through.
    #[default]
    SYS_DEFAULT = 0,
    /// Bengali input through the layout.
    BANGLA = 1,
}

/// Which phase of a keystroke an [`avro_key_event`] is.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum avro_phase {
    /// The key was pressed.
    #[default]
    DOWN = 0,
    /// The key was released.
    UP = 1,
    /// A side-effect-free query.
    TEST = 2,
}

/// One normalised key event, passed by value.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct avro_key_event {
    /// Platform-neutral virtual key; `0` when only `ch` matters.
    pub vk: u32,
    /// The produced character (a Unicode scalar value); `0` for none.
    pub ch: u32,
    /// Shift held.
    pub shift: u8,
    /// Control held.
    pub ctrl: u8,
    /// Alt held.
    pub alt: u8,
    /// The Windows or Command key.
    pub win: u8,
    /// Caps Lock active.
    pub caps_lock: u8,
    /// An [`avro_phase`] value.
    pub phase: u8,
    /// Explicit padding: zero, and ignored.
    pub reserved: [u8; 2],
}

/// What the shell must do for one key.
///
/// By value and caller-owned, so there is nothing to free. `insert` is the
/// UTF-8 of the replacement, at most [`INSERT_CAP`] bytes, NUL-terminated;
/// `insert_len` is its length. A replacement that does not fit is not written
/// at all: `insert_len` is 0, `has_insert` is 0 and the call reports
/// [`avro_status::EDIT_OVERFLOW`], so a shell never writes half a word.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct avro_edit {
    /// UTF-16 code units to erase before the caret.
    pub erase: u32,
    /// The composition ends here.
    pub commit: u8,
    /// The shell should keep a composition open.
    pub composing: u8,
    /// `0` when the host must still type this key.
    pub swallow: u8,
    /// `1` when `insert` holds text.
    pub has_insert: u8,
    /// `insert` valid bytes.
    pub insert_len: u32,
    /// Explicit padding: zero.
    pub reserved: u32,
    /// The replacement text, NUL-terminated.
    pub insert: [u8; INSERT_CAP + 1],
}

impl Default for avro_edit {
    fn default() -> Self {
        Self {
            erase: 0,
            commit: 0,
            composing: 0,
            swallow: 0,
            has_insert: 0,
            insert_len: 0,
            reserved: 0,
            insert: [0; INSERT_CAP + 1],
        }
    }
}

/// The user settings, with the version fields that let a newer shell detect
/// an older library.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct avro_settings {
    /// `size_of::<avro_settings>()` as the caller sees it.
    pub size: u32,
    /// [`ABI_VERSION`].
    pub abi_version: u32,
    /// `VowelFormating`.
    pub vowel_formatting: u8,
    /// `AutomaticallyFixChandra`.
    pub fix_chandra: u8,
    /// `OldStyleReph`.
    pub old_style_reph: u8,
    /// `NumPadBangla`.
    pub numpad_bangla: u8,
    /// `IgnoreCapsLock`.
    pub ignore_caps_lock: u8,
    /// Explicit padding: zero, and ignored.
    pub reserved: [u8; 3],
}

impl Default for avro_settings {
    fn default() -> Self {
        let settings = avro_core::TypingSettings::default();
        Self {
            size: core::mem::size_of::<Self>() as u32,
            abi_version: ABI_VERSION,
            vowel_formatting: u8::from(settings.vowel_formatting),
            fix_chandra: u8::from(settings.fix_chandra),
            old_style_reph: u8::from(settings.old_style_reph),
            numpad_bangla: u8::from(settings.numpad_bangla),
            ignore_caps_lock: u8::from(settings.ignore_caps_lock),
            reserved: [0; 3],
        }
    }
}

/// How a candidate list is built (R-D26). The version fields let a newer
/// shell detect an older library, exactly as [`avro_settings`] does.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct avro_suggestion_options {
    /// `size_of::<avro_suggestion_options>()` as the caller sees it.
    pub size: u32,
    /// [`ABI_VERSION`].
    pub abi_version: u32,
    /// Offer the typed ASCII text as the last candidate.
    pub include_english: u8,
    /// Leave emoji out. Zero means offer them, so a zeroed struct asks for
    /// the default.
    pub no_emoji: u8,
    /// Put the transliteration first (Bongo's default).
    pub phonetic_first: u8,
    /// Explicit padding: zero, and ignored.
    pub reserved: u8,
    /// How many candidates to keep; zero is treated as one.
    pub limit: u32,
}

impl Default for avro_suggestion_options {
    fn default() -> Self {
        Self {
            size: core::mem::size_of::<Self>() as u32,
            abi_version: ABI_VERSION,
            include_english: 0,
            no_emoji: 0,
            phonetic_first: 0,
            reserved: 0,
            limit: 10,
        }
    }
}

mod abi;
mod convert;
mod handle;

pub use abi::*;
pub use handle::{EngineHandle, avro_engine};

#[cfg(feature = "c-smoke")]
pub mod c_smoke;

#[cfg(test)]
mod tests;
