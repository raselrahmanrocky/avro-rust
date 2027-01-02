//! Fixed-layout TSF inline composition: the candidate source for a studio
//! layout.
//!
//! A fixed layout types Bengali script straight from its table, so TSF has no
//! transliteration preedit to show. What it does need is the word typed so far
//! and the candidate list built around that prefix. These tests drive the
//! shipped National (Jatiya) studio layout through [`Session`] the way a shell's
//! key sink does and check both halves:
//!
//! * the keys a user presses (`AltGr+F` for `আ`, then plain `M` for `ম`) reach
//!   `Session::fixed_word` as exactly `আম`, and the suggestion list built from
//!   that prefix offers the typed word plus the dictionary words starting with
//!   it;
//! * a backspace produces the UTF-16 erase/insert edit that takes the typed
//!   word back to `আ`, and `Space`/`Enter` clear the word and its candidates.

use avro_core::dispatch::KeyboardMode;
use avro_core::layout::Layout;
use avro_core::layout::load_json;
use avro_core::layout::studio::studio_vk;
use avro_core::{Edit, KeyEvent, Modifiers, OutputMode, Phase, Session, SuggestionOptions};

/// The Win32 virtual keys the engine reads directly.
const VK_BACK: u32 = 0x08;
const VK_RETURN: u32 = 0x0D;
const VK_SPACE: u32 = 0x20;

const STUDIO_JATIYA: &str = include_str!("../../../tests/fixtures/studio/jatiya.json");

/// The shipped National (Jatiya) studio layout, read by the real reader.
fn studio_layout() -> Layout {
    load_json(STUDIO_JATIYA.as_bytes()).expect("the shipped studio jatiya layout parses")
}

/// A session on the studio layout, in Bangla mode and Unicode output. Unicode
/// is asserted explicitly so a change to the default cannot make the edit
/// counts below mean something else.
fn bangla_session() -> Session {
    let mut session = Session::new(studio_layout()).expect("the studio jatiya session opens");
    session.set_mode(OutputMode::Unicode);
    session.set_keyboard_mode(KeyboardMode::Bangla);
    assert_eq!(session.mode(), OutputMode::Unicode);
    session
}

/// The virtual key a studio key name sits on.
fn vk(name: &str) -> u32 {
    studio_vk(name).unwrap_or_else(|| panic!("`{name}` is not a studio key name"))
}

/// A plain key-down event.
fn plain(name: &str) -> KeyEvent {
    KeyEvent {
        vk: vk(name),
        ch: None,
        modifiers: Modifiers::default(),
        phase: Phase::Down,
    }
}

/// The `AltGr` layer of a studio key. Windows reports AltGr as Ctrl+Alt, and
/// that is the pair the engine reads (`alt && ctrl`).
fn altgr(name: &str) -> KeyEvent {
    KeyEvent {
        vk: vk(name),
        ch: None,
        modifiers: Modifiers {
            ctrl: true,
            alt: true,
            ..Modifiers::default()
        },
        phase: Phase::Down,
    }
}

/// A key-down event for a Win32 virtual key the engine reads directly.
fn win_key(vk: u32) -> KeyEvent {
    KeyEvent {
        vk,
        ch: None,
        modifiers: Modifiers::default(),
        phase: Phase::Down,
    }
}

/// Applies one edit the way a shell must: erase UTF-16 code units before the
/// caret, then insert the replacement text.
fn apply(document: &mut String, edit: &Edit) {
    let units: Vec<u16> = document.encode_utf16().collect();
    let keep = units.len().saturating_sub(edit.erase as usize);
    let mut fresh = String::from_utf16(&units[..keep]).expect("a prefix of valid text");
    fresh.push_str(&edit.insert);
    *document = fresh;
}

/// Types `AltGr+F`, `M` into `session`, applying each edit to `document`.
fn type_aam(session: &mut Session, document: &mut String) {
    for event in [altgr("KeyF"), plain("KeyM")] {
        let edit = session.key(event);
        apply(document, &edit);
    }
    assert_eq!(document, "আম", "AltGr+F then M spells আম");
    assert_eq!(
        session.fixed_word().as_deref(),
        Some("আম"),
        "the fixed word is the Bengali text typed so far"
    );
}

#[test]
fn test_fixed_layout_tsf_composition_prefix_candidates() {
    // The fixture pins the keys these tests use; a layout change must fail here
    // rather than silently turn `আম` into a different word.
    assert_eq!(
        studio_layout()
            .studio
            .as_ref()
            .and_then(|studio| studio.keymap.get("KeyF"))
            .map(|mapping| mapping.altgr.as_str()),
        Some("আ"),
        "AltGr+F is the আ key on the studio jatiya layout"
    );
    assert_eq!(
        studio_layout()
            .studio
            .as_ref()
            .and_then(|studio| studio.keymap.get("KeyM"))
            .map(|mapping| mapping.normal.as_str()),
        Some("ম"),
        "M is the ম key on the studio jatiya layout"
    );

    let mut session = bangla_session();
    let mut document = String::new();

    // Before the first character there is no prefix to build a list around.
    assert!(
        session.suggestion(&SuggestionOptions::default()).is_none(),
        "nothing is suggested for an empty fixed word"
    );

    // AltGr+F types `আ`.
    let first = session.key(altgr("KeyF"));
    assert_eq!(first.erase, 0, "the first character appends");
    assert_eq!(first.insert, "আ");
    apply(&mut document, &first);
    assert_eq!(document, "আ");
    assert_eq!(session.fixed_word().as_deref(), Some("আ"));

    // A suggestion already exists after the first character, and the first row
    // is the word the composition shows.
    let first_list = session
        .suggestion(&SuggestionOptions::default())
        .expect("a fixed layout suggests words after the first character");
    assert_eq!(
        first_list.candidates()[0].text(),
        "আ",
        "the typed prefix is pinned as the first row"
    );
    assert_eq!(first_list.phonetic(), "আ");
    assert_eq!(
        first_list.candidates()[0].text(),
        first_list.phonetic(),
        "the first row is the composition's word"
    );
    assert!(first_list.len() > 1, "dictionary words follow the prefix");
    assert!(
        first_list.texts().any(|text| text == "আমার"),
        "the dictionary already has words for the one-character prefix: {:?}",
        first_list.texts().collect::<Vec<_>>()
    );

    // Plain M appends `ম`.
    let second = session.key(plain("KeyM"));
    assert_eq!(second.erase, 0, "the second character appends");
    assert_eq!(second.insert, "ম");
    apply(&mut document, &second);
    assert_eq!(document, "আম");
    assert_eq!(session.fixed_word().as_deref(), Some("আম"));

    // The candidate source for `আম` includes the typed word and the prefix
    // words the user expects from the dictionary.
    let list = session
        .suggestion(&SuggestionOptions::default())
        .expect("a fixed layout suggests words for the typed prefix");
    assert_eq!(list.phonetic(), "আম");
    assert_eq!(list.candidates()[0].text(), "আম");
    assert_eq!(list.selected(), 0, "the typed word row stays selected");
    let texts: Vec<&str> = list.texts().collect();
    for expected in ["আম", "আমার", "আমাদের"] {
        assert!(
            texts.contains(&expected),
            "the candidate list for আম must contain {expected:?}: {texts:?}"
        );
    }
}

#[test]
fn test_fixed_layout_backspace_and_boundary() {
    // Backspace: after `আম`, one backspace removes the last character only.
    let mut session = bangla_session();
    let mut document = String::new();
    type_aam(&mut session, &mut document);

    let edit = session.key(win_key(VK_BACK));
    assert!(edit.swallow, "the engine owns the replacement");
    assert_eq!(
        edit.erase,
        u32::try_from('ম'.len_utf16()).expect("one UTF-16 code unit"),
        "the edit erases the UTF-16 units of the removed character"
    );
    assert!(edit.insert.is_empty(), "backspace inserts no replacement");
    apply(&mut document, &edit);
    assert_eq!(
        document, "আ",
        "applying the edit takes the document from আম to আ"
    );
    assert_eq!(
        session.fixed_word().as_deref(),
        Some("আ"),
        "the fixed word shrinks to what is left after the backspace"
    );
    let list = session
        .suggestion(&SuggestionOptions::default())
        .expect("the shortened word still has a candidate list");
    assert_eq!(list.candidates()[0].text(), "আ");

    // Space and Enter both end the fixed word: the word stays on screen, the
    // session forgets it, and the empty word has no suggestion.
    for boundary in [VK_SPACE, VK_RETURN] {
        let mut session = bangla_session();
        let mut document = String::new();
        type_aam(&mut session, &mut document);

        let edit = session.key(win_key(boundary));
        assert!(
            edit.is_noop(),
            "{boundary:#x}: the delimiter is left to the host, not edited by the engine"
        );
        assert!(
            !edit.swallow,
            "{boundary:#x}: the host must receive the delimiter"
        );
        apply(&mut document, &edit);
        assert_eq!(document, "আম", "{boundary:#x}: the typed word stays");
        assert_eq!(
            session.fixed_word().as_deref(),
            Some(""),
            "{boundary:#x}: the fixed word is cleared"
        );
        assert!(
            session.fixed_word().is_none_or(|word| word.is_empty()),
            "{boundary:#x}: the session holds no word in progress"
        );
        assert!(
            session.suggestion(&SuggestionOptions::default()).is_none(),
            "{boundary:#x}: no candidates are built for an empty fixed word"
        );
    }
}
