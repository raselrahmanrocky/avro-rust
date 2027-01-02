//! Layout routing and Caps Lock behaviour of the TSF key path.

use std::fs;
use std::path::{Path, PathBuf};

use avro_core::dispatch::KeyboardMode;
use avro_core::layout::{Layout, LayoutId};
use avro_core::{Edit, Phase, Session};
use avro_tsf::key::{self, KeyboardState};
use avro_tsf::store::Store;

const VK_K: u32 = 0x4B;
const VK_J: u32 = 0x4A;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("avro-tsf-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("the test folder is created");
    dir
}

fn settings(layout_id: &str, layout_name: &str, ignore_caps_lock: bool) -> String {
    format!(
        r#"{{"config":{{"config_version":1,"fixed_layouts":{{"layout_id":"{layout_id}","layout_name":"{layout_name}","ignore_caps_lock":{ignore_caps_lock}}}}}}}"#
    )
}

fn stored_session(dir: &Path, ignore_caps_lock: bool) -> Session {
    fs::write(
        dir.join("settings.json"),
        settings("jatiya-modern", "National (Jatiya)", ignore_caps_lock),
    )
    .expect("settings written");
    let store = Store::default();
    store.reload_with(Some(dir.to_path_buf()), Some(dir.join("learned.json")));
    let phonetic = Layout::new(
        LayoutId::from(avro_core::dispatch::PHONETIC_LAYOUT_ID),
        "Avro Phonetic",
    );
    let mut session = Session::new(phonetic).expect("phonetic opens");
    store.apply_to(&mut session);
    session.set_keyboard_mode(KeyboardMode::Bangla);
    session
}

#[test]
fn test_tsf_layout_switching_phonetic_and_fixed() {
    let dir = folder("layout-switch");
    let mut session = stored_session(&dir, true);
    assert!(!session.is_phonetic(), "fixed layout selected from config");
    let edit = session.key(key::event(
        VK_J,
        None,
        KeyboardState::default(),
        Phase::Down,
    ));
    assert_eq!(edit.insert, "ক");

    fs::write(
        dir.join("settings.json"),
        settings("avrophonetic*", "Avro Phonetic", true),
    )
    .expect("settings written");
    let store = Store::default();
    store.reload_with(Some(dir.clone()), Some(dir.join("learned.json")));
    store.apply_to(&mut session);
    session.set_keyboard_mode(KeyboardMode::Bangla);
    assert!(
        session.is_phonetic(),
        "phonetic layout selected from config"
    );
    let edit = session.key(key::event(
        VK_K,
        None,
        KeyboardState::default(),
        Phase::Down,
    ));
    assert_eq!(edit.insert, "ক");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_tsf_ignore_caps_lock_in_bangla() {
    let dir = folder("caps-bangla");
    let mut session = stored_session(&dir, true);
    let caps = KeyboardState {
        caps_lock: true,
        ..KeyboardState::default()
    };
    let plain = key::mode_state(caps, true, true);
    let edit = session.key(key::event(VK_J, None, plain, Phase::Down));
    assert_eq!(
        edit.insert, "ক",
        "Caps Lock must not choose the shifted layer"
    );

    let shifted_caps = KeyboardState {
        shift: true,
        caps_lock: true,
        ..KeyboardState::default()
    };
    let shifted = key::mode_state(shifted_caps, true, true);
    let edit = session.key(key::event(VK_J, None, shifted, Phase::Down));
    assert_eq!(edit.insert, "খ", "Shift still chooses the shifted layer");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_tsf_caps_lock_active_in_english() {
    let state = KeyboardState {
        caps_lock: true,
        ..KeyboardState::default()
    };
    assert!(
        key::mode_state(state, false, true).caps_lock,
        "English mode keeps the OS Caps Lock behaviour"
    );
    let dir = folder("caps-english");
    let mut session = stored_session(&dir, true);
    session.set_keyboard_mode(KeyboardMode::SysDefault);
    let edit = session.key(key::event(VK_K, Some('K'), state, Phase::Down));
    assert_eq!(edit, Edit::noop(), "English keys pass through to the host");
    let _ = fs::remove_dir_all(&dir);
}
