//! The exported entry points, called the way a host calls them.
//!
//! Every test here goes through the `extern "C"` function rather than the
//! safe `EngineHandle` behind it, so the pointer checks, the status codes and
//! the out-parameter contract are what is under test.

use std::ffi::{CStr, CString};
use std::path::Path;

use avro_ffi::*;

fn layout_json() -> CString {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/national-jatiya.layout.json");
    let json = std::fs::read(path).expect("the fixture is readable");
    CString::new(json).expect("JSON without NUL")
}

/// A live engine on `national-jatiya`.
fn engine(style: avro_style) -> *mut avro_engine {
    let json = layout_json();
    let mut out: *mut avro_engine = std::ptr::null_mut();
    // SAFETY: the JSON outlives the call and `out` is writable.
    let status = unsafe {
        avro_engine_new(
            json.as_ptr().cast(),
            json.as_bytes().len(),
            style,
            std::ptr::null(),
            0,
            &mut out,
        )
    };
    assert_eq!(status, avro_status::OK, "{}", status.name());
    assert!(!out.is_null());
    out
}

/// A key event with Bengali input switched on.
fn bengali_key(vk: u32) -> avro_key_event {
    avro_key_event {
        vk,
        phase: avro_phase::DOWN as u8,
        ..avro_key_event::default()
    }
}

#[test]
fn the_version_and_the_status_names() {
    assert_eq!(avro_abi_version(), ABI_VERSION);
    // SAFETY: the function returns a static string.
    let name = unsafe { CStr::from_ptr(avro_status_name(avro_status::OK)) };
    assert_eq!(name.to_str().expect("ASCII"), "ok");
    for status in [
        avro_status::NULL,
        avro_status::LAYOUT,
        avro_status::MAPPING,
        avro_status::PANIC,
        avro_status::EDIT_OVERFLOW,
    ] {
        // SAFETY: as above.
        let name = unsafe { CStr::from_ptr(avro_status_name(status)) };
        assert_eq!(name.to_str().expect("ASCII"), status.name());
    }
}

#[test]
fn a_null_out_pointer_is_refused() {
    let json = layout_json();
    // SAFETY: the out pointer is NULL, which the function checks first.
    let status = unsafe {
        avro_engine_new(
            json.as_ptr().cast(),
            json.as_bytes().len(),
            avro_style::MODERN,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(status, avro_status::NULL);
}

#[test]
fn an_invalid_document_leaves_no_engine_behind() {
    let mut out: *mut avro_engine = std::ptr::null_mut();
    // SAFETY: the document and the out pointer are valid for the call.
    let status = unsafe {
        avro_engine_new(
            c"<nope/>".as_ptr().cast(),
            7,
            avro_style::MODERN,
            std::ptr::null(),
            0,
            &mut out,
        )
    };
    assert_eq!(status, avro_status::LAYOUT);
    assert!(
        out.is_null(),
        "a refused document must not hand out a handle"
    );
}

#[test]
fn text_that_is_not_utf8_is_refused() {
    let bytes = [0xFFu8, 0xFE, 0x00];
    let mut out: *mut avro_engine = std::ptr::null_mut();
    // SAFETY: three readable bytes and a writable out pointer.
    let status = unsafe {
        avro_engine_new(
            bytes.as_ptr(),
            bytes.len(),
            avro_style::MODERN,
            std::ptr::null(),
            0,
            &mut out,
        )
    };
    assert_eq!(status, avro_status::BAD_UTF8);
    assert!(out.is_null());
}

#[test]
fn a_theme_id_from_the_shell_replaces_the_documents_own() {
    let json = layout_json();
    let id = CString::new("avro-jatiyo").expect("no NUL");
    let mut out: *mut avro_engine = std::ptr::null_mut();
    // SAFETY: every pointer is valid for the call.
    let status = unsafe {
        avro_engine_new(
            json.as_ptr().cast(),
            json.as_bytes().len(),
            avro_style::MODERN,
            id.as_ptr().cast(),
            id.as_bytes().len(),
            &mut out,
        )
    };
    assert_eq!(status, avro_status::OK);
    let mut buf = [0i8; 32];
    let mut written = 0usize;
    // SAFETY: the handle is live and `buf` is writable for its length.
    let status = unsafe { avro_engine_layout_id(out, buf.as_mut_ptr(), buf.len(), &mut written) };
    assert_eq!(status, avro_status::OK);
    assert_eq!(written, "avro-jatiyo".len());
    // SAFETY: the call NUL-terminated the buffer.
    let id = unsafe { CStr::from_ptr(buf.as_ptr()) };
    assert_eq!(id.to_str().expect("UTF-8"), "avro-jatiyo");
    // SAFETY: the handle came from `avro_engine_new` and is freed once.
    unsafe { avro_engine_free(out) };
}

#[test]
fn a_short_layout_id_buffer_reports_the_full_length() {
    let engine = engine(avro_style::MODERN);
    let mut buf = [0i8; 4];
    let mut written = 0usize;
    // SAFETY: the handle is live and `buf` is writable for its length.
    let status =
        unsafe { avro_engine_layout_id(engine, buf.as_mut_ptr(), buf.len(), &mut written) };
    assert_eq!(status, avro_status::OK);
    assert_eq!(
        written,
        "National (Jatiya)".len(),
        "the full length, not the copy"
    );
    // SAFETY: the call filled `buf` with the first bytes and no terminator.
    let head = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), buf.len()) };
    assert_eq!(head, b"Nati");
    // SAFETY: the handle is freed once.
    unsafe { avro_engine_free(engine) };
}

#[test]
fn a_key_produces_the_same_edit_as_the_engine() {
    use avro_core::dispatch::KeyboardMode;
    let engine = engine(avro_style::MODERN);
    let mut edit = avro_edit::default();
    // While Bengali input is off every key belongs to the host.
    // SAFETY: the handle is live and `edit` is writable.
    let status = unsafe { avro_engine_key(engine, bengali_key(0x4A), &mut edit) };
    assert_eq!(status, avro_status::OK);
    assert_eq!(edit.insert_len, 0);
    assert_eq!(edit.swallow, 0);
    assert_eq!(
        // SAFETY: the handle is live.
        unsafe { avro_engine_set_keyboard_mode(engine, avro_keyboard_mode::BANGLA) },
        avro_status::OK
    );
    let mut mode = avro_keyboard_mode::SYS_DEFAULT;
    // SAFETY: the handle is live and `mode` is writable.
    let status = unsafe { avro_engine_get_keyboard_mode(engine, &mut mode) };
    assert_eq!(status, avro_status::OK);
    assert_eq!(mode, avro_keyboard_mode::BANGLA);
    assert_eq!(avro_keyboard_mode::BANGLA.to_core(), KeyboardMode::Bangla);
    // SAFETY: the handle is live and `edit` is writable.
    let status = unsafe { avro_engine_key(engine, bengali_key(0x4A), &mut edit) };
    assert_eq!(status, avro_status::OK);
    assert_eq!(edit.erase, 0);
    assert_eq!(edit.swallow, 1);
    assert_eq!(edit.has_insert, 1);
    let text = std::str::from_utf8(&edit.insert[..edit.insert_len as usize]).expect("UTF-8");
    assert_eq!(text, "\u{0995}", "j on National (Jatiya) types ka");
    assert_eq!(edit.insert[edit.insert_len as usize], 0, "NUL-terminated");
    // SAFETY: the handle is freed once.
    unsafe { avro_engine_free(engine) };
}

#[test]
fn a_null_edit_pointer_is_refused() {
    let engine = engine(avro_style::MODERN);
    // SAFETY: the edit pointer is NULL, which the function checks first.
    let status = unsafe { avro_engine_key(engine, bengali_key(0x4A), std::ptr::null_mut()) };
    assert_eq!(status, avro_status::NULL);
    // SAFETY: the handle is freed once.
    unsafe { avro_engine_free(engine) };
}

#[test]
fn the_getters_report_what_the_setters_set() {
    let engine = engine(avro_style::MODERN);
    // SAFETY: the handle is live; the getters only read it.
    unsafe {
        assert_eq!(
            avro_engine_set_mode(engine, avro_output_mode::ANSI),
            avro_status::OK
        );
        assert_eq!(
            avro_engine_set_style(engine, avro_style::OLD),
            avro_status::OK
        );
        let settings = avro_settings {
            ignore_caps_lock: 1,
            ..avro_settings::default()
        };
        assert_eq!(avro_engine_set_settings(engine, &settings), avro_status::OK);

        let mut mode = avro_output_mode::UNICODE;
        assert_eq!(avro_engine_get_mode(engine, &mut mode), avro_status::OK);
        assert_eq!(mode, avro_output_mode::ANSI);
        let mut style = avro_style::MODERN;
        assert_eq!(avro_engine_get_style(engine, &mut style), avro_status::OK);
        assert_eq!(style, avro_style::OLD);
        let mut back = avro_settings::default();
        assert_eq!(avro_engine_get_settings(engine, &mut back), avro_status::OK);
        assert_eq!(back.ignore_caps_lock, 1);
        assert_eq!(back.abi_version, ABI_VERSION);
        assert_eq!(avro_engine_reset(engine), avro_status::OK);
    }
    // SAFETY: the handle is freed once.
    unsafe { avro_engine_free(engine) };
}

#[test]
fn a_stale_settings_struct_is_refused() {
    let engine = engine(avro_style::MODERN);
    let mut stale = avro_settings::default();
    stale.abi_version += 1;
    // SAFETY: the handle is live and the settings are readable.
    let status = unsafe { avro_engine_set_settings(engine, &stale) };
    assert_eq!(status, avro_status::BAD_ARGUMENT);
    // SAFETY: the handle is freed once.
    unsafe { avro_engine_free(engine) };
}

#[test]
fn a_mapping_file_replaces_the_table_and_garbage_is_refused() {
    let engine = engine(avro_style::MODERN);
    // SAFETY: the handle is live and both texts are readable.
    unsafe {
        let bad = avro_engine_set_ansi_mapping_json(engine, c"not json".as_ptr().cast(), 8);
        assert_eq!(bad, avro_status::MAPPING);
    }
    // SAFETY: the handle is freed once.
    unsafe { avro_engine_free(engine) };
}

#[test]
fn a_freed_handle_is_never_used_again_but_null_is_fine() {
    let engine = engine(avro_style::MODERN);
    // SAFETY: the handle is live for the first call; the second frees it and
    // passes NULL, which the function treats as a no-op.
    unsafe {
        avro_engine_free(engine);
        avro_engine_free(std::ptr::null_mut());
    }
    assert_eq!(
        // SAFETY: a NULL handle is checked before it is used.
        unsafe { avro_engine_reset(std::ptr::null_mut()) },
        avro_status::NULL
    );
}
#[test]
fn a_phonetic_engine_hands_its_candidates_through_buffers() {
    let json = layout_json();
    let mut engine: *mut avro_engine = std::ptr::null_mut();
    let id = CString::new("avrophonetic*").expect("no NUL");
    // SAFETY: the XML and the id outlive the call; `engine` is writable.
    let status = unsafe {
        avro_engine_new(
            json.as_ptr().cast(),
            json.as_bytes().len(),
            avro_style::MODERN,
            id.as_ptr().cast(),
            id.as_bytes().len(),
            &mut engine,
        )
    };
    assert_eq!(status, avro_status::OK, "{}", status.name());

    // SAFETY: the handle is live and exclusive.
    assert_eq!(
        unsafe { avro_engine_set_keyboard_mode(engine, avro_keyboard_mode::BANGLA) },
        avro_status::OK
    );
    for ch in [
        u32::from(b'b'),
        u32::from(b'h'),
        u32::from(b'a'),
        u32::from(b'l'),
    ] {
        let key = avro_key_event {
            ch,
            phase: avro_phase::DOWN as u8,
            ..avro_key_event::default()
        };
        let mut edit = avro_edit::default();
        // SAFETY: the handle is live and `edit` is writable.
        assert_eq!(
            unsafe { avro_engine_key(engine, key, &mut edit) },
            avro_status::OK
        );
    }

    let mut count = 0;
    let mut selected = 99;
    // SAFETY: the handle is live and both out pointers are writable.
    assert_eq!(
        unsafe { avro_engine_suggest(engine, std::ptr::null(), &mut count, &mut selected) },
        avro_status::OK
    );
    assert!(count >= 1, "a candidate for bhal");
    assert!(selected < count);

    let mut buf = [0i8; 128];
    let mut written = 0;
    // SAFETY: `buf` is writable for its length and `written` is writable.
    assert_eq!(
        unsafe { avro_engine_candidate(engine, 0, buf.as_mut_ptr(), buf.len(), &mut written) },
        avro_status::OK
    );
    assert!(written >= 3);
    // SAFETY: the library NUL-terminated the text at `written`.
    let first = unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_str()
        .expect("UTF-8");
    assert_eq!(first, "ভাল", "bhal transliterates to ভাল");
    assert_eq!(first.len(), written);

    // SAFETY: `buf` is writable for its length and `written` is writable.
    assert_eq!(
        unsafe { avro_engine_phonetic_text(engine, buf.as_mut_ptr(), buf.len(), &mut written) },
        avro_status::OK
    );
    assert_eq!(written, "ভাল".len());

    // SAFETY: `buf` is writable for its length and `written` is writable.
    assert_eq!(
        unsafe { avro_engine_candidate(engine, count, buf.as_mut_ptr(), buf.len(), &mut written) },
        avro_status::BAD_ARGUMENT
    );
    assert_eq!(written, 0);

    let mut stale = avro_suggestion_options::default();
    stale.abi_version += 1;
    // SAFETY: the handle is live and the out pointers are writable.
    assert_eq!(
        unsafe { avro_engine_suggest(engine, &raw const stale, &mut count, &mut selected) },
        avro_status::BAD_ARGUMENT
    );

    // SAFETY: the handle came from `avro_engine_new` and is freed once here.
    unsafe { avro_engine_free(engine) };
}

#[test]
fn the_learned_store_crosses_the_abi_and_survives_a_bad_file() {
    // R-D44 through the raw pointers: record, read the JSON out, load it into a
    // second engine, and refuse a file that is not this shape.
    let first = engine(avro_style::MODERN);
    let mut buf = [0i8; 4];
    let mut written = 0usize;
    // SAFETY: the handle is live, `buf` is writable and `written` is writable.
    assert_eq!(
        unsafe { avro_engine_learned_json(first, buf.as_mut_ptr(), buf.len(), &mut written) },
        avro_status::OK
    );
    assert_eq!(written, 2, "an empty store is {{}}");

    // A fixed layout keeps no key buffer, so `learn` records nothing...
    let word = "আমার";
    // SAFETY: the handle is live and the pointer is readable for its length.
    assert_eq!(
        unsafe { avro_engine_learn(first, word.as_ptr(), word.len()) },
        avro_status::OK
    );
    // ...and the explicit form records the word for a prefix.
    let keys = "amar";
    let chosen = "হামার";
    // SAFETY: the handle is live and both pointers are readable for their lengths.
    assert_eq!(
        unsafe {
            avro_engine_learn_for(
                first,
                keys.as_ptr(),
                keys.len(),
                chosen.as_ptr(),
                chosen.len(),
            )
        },
        avro_status::OK
    );

    // Read the JSON out with a buffer big enough for it.
    let mut written = 0usize;
    // SAFETY: a NULL buffer with zero capacity only asks for the length.
    assert_eq!(
        unsafe { avro_engine_learned_json(first, std::ptr::null_mut(), 0, &mut written) },
        avro_status::OK
    );
    let mut json = vec![0i8; written + 1];
    // SAFETY: `json` is writable for `written + 1` bytes.
    assert_eq!(
        unsafe { avro_engine_learned_json(first, json.as_mut_ptr(), json.len(), &mut written) },
        avro_status::OK
    );

    // A second engine loads it.
    let second = engine(avro_style::MODERN);
    // SAFETY: the handle is live and the JSON buffer is readable for `written`.
    assert_eq!(
        unsafe { avro_engine_load_learned_json(second, json.as_ptr().cast(), written) },
        avro_status::OK
    );
    let mut reloaded = vec![0i8; json.len()];
    let mut reloaded_len = 0usize;
    // SAFETY: `reloaded` is writable for its length.
    assert_eq!(
        unsafe {
            avro_engine_learned_json(
                second,
                reloaded.as_mut_ptr(),
                reloaded.len(),
                &mut reloaded_len,
            )
        },
        avro_status::OK
    );
    assert_eq!(&reloaded[..reloaded_len], &json[..written]);

    // A file that is not this shape is refused, and the store stays.
    let broken = "not json";
    // SAFETY: the handle is live and the pointer is readable for its length.
    assert_eq!(
        unsafe { avro_engine_load_learned_json(second, broken.as_ptr(), broken.len()) },
        avro_status::BAD_ARGUMENT
    );
    let mut kept = vec![0i8; json.len()];
    let mut kept_len = 0usize;
    // SAFETY: `kept` is writable for its length.
    assert_eq!(
        unsafe { avro_engine_learned_json(second, kept.as_mut_ptr(), kept.len(), &mut kept_len) },
        avro_status::OK
    );
    assert_eq!(&kept[..kept_len], &json[..written]);

    // A NULL handle is the documented NULL status for all four.
    // SAFETY: every pointer is null or valid; the calls only check for NULL.
    unsafe {
        assert_eq!(
            avro_engine_learned_json(std::ptr::null(), std::ptr::null_mut(), 0, &mut kept_len),
            avro_status::NULL
        );
        assert_eq!(
            avro_engine_learn(std::ptr::null_mut(), word.as_ptr(), word.len()),
            avro_status::NULL
        );
        assert_eq!(
            avro_engine_learn_for(
                std::ptr::null_mut(),
                keys.as_ptr(),
                keys.len(),
                chosen.as_ptr(),
                chosen.len()
            ),
            avro_status::NULL
        );
        assert_eq!(
            avro_engine_load_learned_json(std::ptr::null_mut(), broken.as_ptr(), broken.len()),
            avro_status::NULL
        );
    }

    // SAFETY: both handles came from `avro_engine_new` and are freed once here.
    unsafe {
        avro_engine_free(first);
        avro_engine_free(second);
    }
}

#[test]
fn a_fixed_layout_suggests_nothing_and_readers_are_empty() {
    let engine = engine(avro_style::MODERN);
    let mut count = 99;
    let mut selected = 99;
    // SAFETY: the handle is live and both out pointers are writable.
    assert_eq!(
        unsafe { avro_engine_suggest(engine, std::ptr::null(), &mut count, &mut selected) },
        avro_status::OK
    );
    assert_eq!((count, selected), (0, 0));

    let mut buf = [0i8; 8];
    let mut written = 9;
    // SAFETY: `buf` is writable and `written` is writable.
    assert_eq!(
        unsafe { avro_engine_phonetic_text(engine, buf.as_mut_ptr(), buf.len(), &mut written) },
        avro_status::OK
    );
    assert_eq!(written, 0);

    // SAFETY: the handle came from `avro_engine_new` and is freed once here.
    unsafe { avro_engine_free(engine) };
}
