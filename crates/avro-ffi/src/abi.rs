//! The exported `extern "C"` entry points.
//!
//! Every wrapper here does only what has to happen on the far side of the
//! boundary: check pointers, turn them into references, run the safe
//! operation in [`crate::handle`], and turn a panic into
//! [`avro_status::PANIC`]. The logic itself is safe Rust and is tested as
//! such, so a bug in it fails a unit test before it reaches a host.

use core::ffi::c_char;
use core::panic::AssertUnwindSafe;
use std::panic::{catch_unwind, resume_unwind};

use crate::convert;
use crate::handle::EngineHandle;
use crate::{
    ABI_VERSION, avro_edit, avro_engine, avro_key_event, avro_keyboard_mode, avro_output_mode,
    avro_settings, avro_status, avro_style, avro_suggestion_options,
};

/// Runs `body`, turning a panic into [`avro_status::PANIC`].
///
/// A `bad_alloc`/`unwind_abort` panic is resumed, because the process cannot
/// continue safely after it; every other panic becomes a status code, so a
/// host never sees an unwind cross the C boundary.
fn guard<R>(on_panic: R, body: impl FnOnce() -> avro_status) -> avro_status
where
    R: FnOnce() -> avro_status,
{
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(status) => status,
        Err(payload) => {
            if panic_is_abort(&payload) {
                resume_unwind(payload);
            }
            on_panic()
        }
    }
}

/// Whether a panic payload means the process must stop rather than recover.
fn panic_is_abort(payload: &Box<dyn std::any::Any + Send>) -> bool {
    payload
        .downcast_ref::<&str>()
        .is_some_and(|text| text.contains("unwind_abort") || text.contains("bad_alloc"))
        || payload
            .downcast_ref::<String>()
            .is_some_and(|text| text.contains("unwind_abort") || text.contains("bad_alloc"))
}

/// The version of the ABI this library implements.
#[unsafe(no_mangle)]
pub extern "C" fn avro_abi_version() -> u32 {
    ABI_VERSION
}

/// A static, NUL-terminated name for `status`; never NULL.
#[unsafe(no_mangle)]
pub extern "C" fn avro_status_name(status: avro_status) -> *const c_char {
    // The strings are ASCII with a trailing NUL, so the pointer stays valid
    // for the whole process and the caller never frees it.
    const NAMES: [&str; 8] = [
        "ok\0",
        "a required pointer was NULL\0",
        "not valid UTF-8\0",
        "bad argument\0",
        "the layout could not be opened\0",
        "not a mapping file\0",
        "the engine panicked\0",
        "the edit does not fit the buffer\0",
    ];
    let index = status as usize;
    let text = NAMES.get(index).copied().unwrap_or("unknown status\0");
    text.as_ptr().cast()
}

/// Creates an engine from a layout document.
///
/// # Safety
///
/// `layout_xml` must be valid for `len` bytes (or NULL when `len` is 0),
/// `app_id` likewise for `app_id_len`, and `out` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_new(
    layout_xml: *const u8,
    len: usize,
    style: avro_style,
    app_id: *const u8,
    app_id_len: usize,
    out: *mut *mut avro_engine,
) -> avro_status {
    if out.is_null() {
        return avro_status::NULL;
    }
    // SAFETY: `out` is non-NULL and writable.
    unsafe { out.write(core::ptr::null_mut()) };
    guard(
        || avro_status::PANIC,
        || {
            // SAFETY: guaranteed by the caller.
            let xml = match unsafe { convert::text(layout_xml, len) } {
                Ok(xml) => xml,
                Err(status) => return status,
            };
            // SAFETY: guaranteed by the caller.
            let id = match unsafe { convert::text(app_id, app_id_len) } {
                Ok(id) => id,
                Err(status) => return status,
            };
            match EngineHandle::new(xml, style, id) {
                Ok(engine) => {
                    // `Box::into_raw` hands ownership to the caller, which
                    // gives it back through `avro_engine_free`.
                    // SAFETY: `out` is non-NULL and writable, checked above.
                    unsafe { out.write(Box::into_raw(Box::new(engine))) };
                    avro_status::OK
                }
                Err(status) => status,
            }
        },
    )
}

/// Frees an engine; NULL is a no-op.
///
/// # Safety
///
/// `engine` is NULL or a pointer from [`avro_engine_new`] that has not been
/// freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_free(engine: *mut avro_engine) {
    if engine.is_null() {
        return;
    }
    // A panic in `Drop` cannot be reported to a void function; the handle's
    // `Drop` is the `Session`'s, which does not panic.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the caller gives back a pointer from `new` exactly once.
        drop(unsafe { Box::from_raw(engine) });
    }));
}

/// Handles one key; `out` is written even when the status is not `OK`.
///
/// # Safety
///
/// `engine` must be a live handle and `out` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_key(
    engine: *mut avro_engine,
    event: avro_key_event,
    out: *mut avro_edit,
) -> avro_status {
    if engine.is_null() || out.is_null() {
        return avro_status::NULL;
    }
    // A caller that ignores a status never reads a stale edit.
    // SAFETY: `out` is non-NULL and writable.
    unsafe { out.write(avro_edit::default()) };
    guard(
        || avro_status::PANIC,
        || {
            // SAFETY: the caller guarantees a live handle.
            let engine = unsafe { &mut *engine };
            match engine.key(event) {
                Ok(edit) => {
                    // SAFETY: `out` is non-NULL and writable, checked above.
                    unsafe { out.write(edit) };
                    avro_status::OK
                }
                Err(status) => status,
            }
        },
    )
}

/// A wrapper for the entry points that only take a handle.
///
/// The body is written as a closure over nothing, so the macro needs no type
/// annotation and an early `return` inside it still means the status.
macro_rules! with_engine {
    ($engine:expr, $body:expr) => {{
        if $engine.is_null() {
            return avro_status::NULL;
        }
        let ptr = $engine;
        guard(
            || avro_status::PANIC,
            move || {
                // SAFETY: the pointer was checked for NULL; the caller guarantees
                // it is a live handle.
                let engine: &mut avro_engine = unsafe { &mut *ptr };
                let body = $body;
                body(engine)
            },
        )
    }};
}

/// Forgets the word in progress.
///
/// # Safety
///
/// `engine` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_reset(engine: *mut avro_engine) -> avro_status {
    with_engine!(engine, |engine: &mut avro_engine| {
        engine.reset();
        avro_status::OK
    })
}

/// Switches the output encoding.
///
/// # Safety
///
/// `engine` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_set_mode(
    engine: *mut avro_engine,
    mode: avro_output_mode,
) -> avro_status {
    with_engine!(engine, |engine: &mut avro_engine| {
        engine.set_mode(mode);
        avro_status::OK
    })
}

/// Switches the typing style.
///
/// # Safety
///
/// `engine` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_set_style(
    engine: *mut avro_engine,
    style: avro_style,
) -> avro_status {
    with_engine!(engine, |engine: &mut avro_engine| {
        match engine.set_style(style) {
            Ok(()) => avro_status::OK,
            Err(status) => status,
        }
    })
}

/// Replaces the settings.
///
/// # Safety
///
/// `engine` must be a live handle and `settings` must be readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_set_settings(
    engine: *mut avro_engine,
    settings: *const avro_settings,
) -> avro_status {
    if engine.is_null() || settings.is_null() {
        return avro_status::NULL;
    }
    // SAFETY: `settings` was checked for NULL and the caller guarantees it is
    // readable; it is `Copy`, so nothing borrows it afterwards.
    let settings = unsafe { *settings };
    with_engine!(engine, |engine: &mut avro_engine| {
        match engine.set_settings(settings) {
            Ok(()) => avro_status::OK,
            Err(status) => status,
        }
    })
}

/// Turns Bengali input on or off.
///
/// # Safety
///
/// `engine` must be a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_set_keyboard_mode(
    engine: *mut avro_engine,
    mode: avro_keyboard_mode,
) -> avro_status {
    with_engine!(engine, |engine: &mut avro_engine| {
        engine.set_keyboard_mode(mode);
        avro_status::OK
    })
}

/// Replaces the ANSI mapping from the text of a mapping file.
///
/// # Safety
///
/// `engine` must be a live handle; `json` must be valid for `len` bytes (or
/// NULL when `len` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_set_ansi_mapping_json(
    engine: *mut avro_engine,
    json: *const u8,
    len: usize,
) -> avro_status {
    if engine.is_null() {
        return avro_status::NULL;
    }
    with_engine!(engine, |engine: &mut avro_engine| {
        // SAFETY: guaranteed by the caller.
        let text = unsafe { convert::text(json, len) };
        let text = match text {
            Ok(text) => text,
            Err(status) => return status,
        };
        match engine.set_ansi_mapping_json(text) {
            Ok(()) => avro_status::OK,
            Err(status) => status,
        }
    })
}

/// Records one committed candidate against the keys typed so far (R-D44).
///
/// `word` is UTF-8. A handle with no word in progress records nothing and
/// answers `AVRO_STATUS_OK`: a fixed layout keeps no buffer, and a host that
/// remembers its own prefix calls `avro_engine_learn_for` instead.
///
/// # Safety
///
/// `engine` must be a live handle and `word` must point at `word_len` readable
/// bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_learn(
    engine: *mut avro_engine,
    word: *const u8,
    word_len: usize,
) -> avro_status {
    if engine.is_null() {
        return avro_status::NULL;
    }
    with_engine!(engine, |engine: &mut avro_engine| {
        // SAFETY: guaranteed by the caller.
        let word = match unsafe { convert::text(word, word_len) } {
            Ok(word) => word,
            Err(status) => return status,
        };
        let _ = engine.learn(word);
        avro_status::OK
    })
}

/// Records one committed candidate against an explicit prefix (R-D44).
///
/// `keys` is the ASCII typed since the word began and `word` the Bengali text
/// the user chose. Both are UTF-8.
///
/// # Safety
///
/// `engine` must be a live handle and both pointers must be readable for their
/// lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_learn_for(
    engine: *mut avro_engine,
    keys: *const u8,
    keys_len: usize,
    word: *const u8,
    word_len: usize,
) -> avro_status {
    if engine.is_null() {
        return avro_status::NULL;
    }
    with_engine!(engine, |engine: &mut avro_engine| {
        // SAFETY: guaranteed by the caller.
        let keys = match unsafe { convert::text(keys, keys_len) } {
            Ok(keys) => keys,
            Err(status) => return status,
        };
        // SAFETY: as above.
        let word = match unsafe { convert::text(word, word_len) } {
            Ok(word) => word,
            Err(status) => return status,
        };
        let _ = engine.learn_for(keys, word);
        avro_status::OK
    })
}

/// Copies the learned store as JSON into `buf`, NUL-terminated.
///
/// The library does no I/O: the host writes the bytes to its own file. `*written`
/// is the full length, so a buffer that was too small is detected the same way
/// as for the other text getters.
///
/// # Safety
///
/// `engine` must be a live handle; `buf` must be writable for `cap` bytes and
/// `written` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_learned_json(
    engine: *const avro_engine,
    buf: *mut c_char,
    cap: usize,
    written: *mut usize,
) -> avro_status {
    if engine.is_null() || written.is_null() || (buf.is_null() && cap > 0) {
        return avro_status::NULL;
    }
    guard(
        || avro_status::PANIC,
        || {
            // SAFETY: `engine` was checked for NULL; the caller guarantees it
            // is live.
            let engine: &avro_engine = unsafe { &*engine };
            let json = engine.learned_json();
            // SAFETY: `buf` and `written` are writable by the caller's
            // contract, checked above.
            unsafe { copy_text(&json, buf, cap, written) };
            avro_status::OK
        },
    )
}

/// Replaces the learned store from JSON, the format
/// `avro_engine_learned_json` produced.
///
/// A file that is not that shape answers `AVRO_STATUS_BAD_ARGUMENT` and leaves
/// the previous store in place, so a hand-edited typo costs one session of
/// learning rather than the whole profile.
///
/// # Safety
///
/// `engine` must be a live handle and `json` must point at `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_load_learned_json(
    engine: *mut avro_engine,
    json: *const u8,
    len: usize,
) -> avro_status {
    if engine.is_null() {
        return avro_status::NULL;
    }
    with_engine!(engine, |engine: &mut avro_engine| {
        // SAFETY: guaranteed by the caller.
        let text = match unsafe { convert::text(json, len) } {
            Ok(text) => text,
            Err(status) => return status,
        };
        if engine.load_learned_json(text) {
            avro_status::OK
        } else {
            avro_status::BAD_ARGUMENT
        }
    })
}

/// A wrapper for the getters: they take a const handle and return one value.
macro_rules! getter {
    ($name:ident, $ty:ty, $method:ident, $doc:literal) => {
        #[doc = $doc]
        ///
        /// # Safety
        ///
        /// `engine` must be a live handle and `out` must be writable.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(engine: *const avro_engine, out: *mut $ty) -> avro_status {
            if engine.is_null() || out.is_null() {
                return avro_status::NULL;
            }
            guard(
                || avro_status::PANIC,
                || {
                    // SAFETY: both pointers were checked for NULL.
                    let engine: &avro_engine = unsafe { &*engine };
                    let value = engine.$method();
                    // SAFETY: `out` is non-NULL and writable.
                    unsafe { out.write(value) };
                    avro_status::OK
                },
            )
        }
    };
}

getter!(
    avro_engine_get_mode,
    avro_output_mode,
    mode,
    "The output encoding in use."
);
getter!(
    avro_engine_get_style,
    avro_style,
    style,
    "The typing style in use."
);
getter!(
    avro_engine_get_settings,
    avro_settings,
    settings,
    "The settings in use."
);
getter!(
    avro_engine_get_keyboard_mode,
    avro_keyboard_mode,
    keyboard_mode,
    "The engine on/off mode in use."
);

/// Copies `text` into a caller buffer: at most `cap` bytes, NUL-terminated
/// when it fits, with the full length written to `written`.
///
/// # Safety
///
/// `buf` must be writable for `cap` bytes, and `written` writable.
unsafe fn copy_text(text: &str, buf: *mut c_char, cap: usize, written: *mut usize) {
    let bytes = text.as_bytes();
    let n = bytes.len().min(cap);
    if n > 0 {
        // SAFETY: `buf` is writable for `cap` bytes and `n <= cap`.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), buf.cast(), n) };
    }
    if cap > bytes.len() {
        // SAFETY: there is room for the terminator after `n == len`.
        unsafe { buf.add(n).write(0) };
    }
    // SAFETY: `written` is writable by the caller's contract.
    unsafe { written.write(bytes.len()) };
}

/// The layout id, copied into `buf` as UTF-8 and NUL-terminated.
///
/// `*written` is the full length, so a caller whose buffer was too small
/// compares it with `cap` and retries with a larger one.
///
/// # Safety
///
/// `engine` must be a live handle; `buf` must be writable for `cap` bytes and
/// `written` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_layout_id(
    engine: *const avro_engine,
    buf: *mut c_char,
    cap: usize,
    written: *mut usize,
) -> avro_status {
    if engine.is_null() || written.is_null() || (buf.is_null() && cap > 0) {
        return avro_status::NULL;
    }
    guard(
        || avro_status::PANIC,
        || {
            // SAFETY: `engine` was checked for NULL; the caller guarantees it
            // is live.
            let engine: &avro_engine = unsafe { &*engine };
            // SAFETY: `buf` and `written` are writable by the caller's
            // contract, checked above.
            unsafe { copy_text(engine.layout_id(), buf, cap, written) };
            avro_status::OK
        },
    )
}

/// Builds the candidate list for the word being typed.
///
/// `count` receives how many candidates there are and `selected` the index a
/// window should highlight. A fixed layout has no list, so both are zero.
/// A NULL `options` means [`avro_suggestion_options::default`].
///
/// # Safety
///
/// `engine` must be a live handle; `count` and `selected` must be writable;
/// `options`, when not NULL, must be readable for `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_suggest(
    engine: *mut avro_engine,
    options: *const avro_suggestion_options,
    count: *mut u32,
    selected: *mut u32,
) -> avro_status {
    if engine.is_null() || count.is_null() || selected.is_null() {
        return avro_status::NULL;
    }
    guard(
        || avro_status::PANIC,
        || {
            // SAFETY: `engine` was checked for NULL; the caller guarantees it
            // is live and exclusive for this call.
            let engine: &mut avro_engine = unsafe { &mut *engine };
            let options = if options.is_null() {
                avro_suggestion_options::default()
            } else {
                // SAFETY: `options` is readable for `size` bytes per the
                // caller's contract.
                unsafe { *options }
            };
            let options = match options.to_core() {
                Ok(options) => options,
                Err(status) => return status,
            };
            let (found, chosen) = engine.suggest(&options);
            // SAFETY: both out pointers were checked for NULL.
            unsafe {
                count.write(found);
                selected.write(chosen);
            }
            avro_status::OK
        },
    )
}

/// Copies the candidate at `index` from the list [`avro_engine_suggest`]
/// built into `buf`, NUL-terminated.
///
/// `*written` is the full length; an index past the end is
/// [`avro_status::BAD_ARGUMENT`] with zero written.
///
/// # Safety
///
/// `engine` must be a live handle; `buf` must be writable for `cap` bytes and
/// `written` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_candidate(
    engine: *const avro_engine,
    index: u32,
    buf: *mut c_char,
    cap: usize,
    written: *mut usize,
) -> avro_status {
    if engine.is_null() || written.is_null() || (buf.is_null() && cap > 0) {
        return avro_status::NULL;
    }
    guard(
        || avro_status::PANIC,
        || {
            // SAFETY: `engine` was checked for NULL; the caller guarantees it
            // is live.
            let engine: &avro_engine = unsafe { &*engine };
            let Some(text) = engine.candidate(index) else {
                // SAFETY: `written` was checked for NULL.
                unsafe { written.write(0) };
                return avro_status::BAD_ARGUMENT;
            };
            // SAFETY: `buf` and `written` are writable by the caller's
            // contract, checked above.
            unsafe { copy_text(text, buf, cap, written) };
            avro_status::OK
        },
    )
}

/// Copies the transliteration the candidate list was built around into `buf`,
/// NUL-terminated (empty for a fixed layout).
///
/// # Safety
///
/// `engine` must be a live handle; `buf` must be writable for `cap` bytes and
/// `written` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn avro_engine_phonetic_text(
    engine: *const avro_engine,
    buf: *mut c_char,
    cap: usize,
    written: *mut usize,
) -> avro_status {
    if engine.is_null() || written.is_null() || (buf.is_null() && cap > 0) {
        return avro_status::NULL;
    }
    guard(
        || avro_status::PANIC,
        || {
            // SAFETY: `engine` was checked for NULL; the caller guarantees it
            // is live.
            let engine: &avro_engine = unsafe { &*engine };
            // SAFETY: `buf` and `written` are writable by the caller's
            // contract, checked above.
            unsafe { copy_text(engine.phonetic(), buf, cap, written) };
            avro_status::OK
        },
    )
}
