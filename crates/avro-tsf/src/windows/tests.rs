//! Tests for the platform layer that never touch a COM object.
//!
//! The interfaces themselves need a live text framework; everything here is
//! the judgement the service makes before it calls one, so a wrong answer is a
//! test failure instead of a dead key in a document.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_F1, VK_LEFT, VK_LWIN, VK_MENU, VK_OEM_1,
    VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_PRIOR, VK_RWIN, VK_SHIFT,
    VK_SPACE, VK_TAB,
};

use windows::core::Interface;

use super::service::{is_dead_key_position, modifier_bits, shortcut_allowed};
use super::{CLSID, ClassFactory, DllCanUnloadNow};
use crate::key::KeyboardState;

#[test]
fn the_class_factory_hands_out_the_class_as_itself() {
    let factory: windows::Win32::System::Com::IClassFactory = ClassFactory.into();
    let unknown: windows::core::IUnknown = factory.cast().expect("the factory is an IUnknown");
    let same: windows::Win32::System::Com::IClassFactory =
        unknown.cast().expect("the factory is an IClassFactory");
    assert_eq!(
        windows::core::Interface::as_raw(&unknown),
        windows::core::Interface::as_raw(&same)
    );
}

#[test]
fn the_shell_stays_loaded() {
    // Unloading a TSF DLL while a document still references it is the failure
    // mode this answer exists to avoid.
    assert_eq!(DllCanUnloadNow(), windows::Win32::Foundation::S_FALSE);
    assert_ne!(CLSID, windows::core::GUID::zeroed());
}

#[test]
fn modifier_bits_follow_tsf_conventions() {
    assert_eq!(modifier_bits(false, false, false, false), 0);
    assert_eq!(modifier_bits(true, false, false, false), 0x0001);
    assert_eq!(modifier_bits(false, true, false, false), 0x0002);
    assert_eq!(modifier_bits(false, false, true, false), 0x0004);
    assert_eq!(modifier_bits(false, false, false, true), 0x0008);
    assert_eq!(modifier_bits(true, true, true, true), 0x000f);
}

#[test]
fn only_plain_keys_go_to_the_layout() {
    // A shortcut belongs to the application; only a bare key goes through
    // ToUnicodeEx, which is the call whose dead-key state we must not disturb.
    assert!(shortcut_allowed(VK_OEM_1.0 as u32, 0));
    assert!(shortcut_allowed(b'1' as u32, 0));
    assert!(shortcut_allowed(VK_SPACE.0 as u32, 0));
    assert!(shortcut_allowed(VK_BACK.0 as u32, 0));
    assert!(shortcut_allowed(b'A' as u32, 0x0001));
    assert!(shortcut_allowed(b'E' as u32, 0x0006));
    assert!(shortcut_allowed(VK_BACK.0 as u32, 0x0002));

    assert!(!shortcut_allowed(b'A' as u32, 0x0002));
    assert!(!shortcut_allowed(b'A' as u32, 0x0001 | 0x0002));
    assert!(!shortcut_allowed(VK_DELETE.0 as u32, 0x0002));
    assert!(!shortcut_allowed(VK_TAB.0 as u32, 0x0004));
    assert!(!shortcut_allowed(b'Z' as u32, 0x0008));

    for vk in [
        VK_SHIFT, VK_CONTROL, VK_MENU, VK_CAPITAL, VK_LWIN, VK_RWIN, VK_F1, VK_LEFT, VK_PRIOR,
    ] {
        assert!(!shortcut_allowed(vk.0 as u32, 0), "{vk:?}");
    }
}

#[test]
fn the_dead_key_positions_belong_to_the_engine() {
    // On the US layout these keys can produce a dead accent; the service has
    // to see them as keys so the accent cannot leak into a Bengali word.
    for vk in [
        VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7,
    ] {
        assert!(shortcut_allowed(vk.0 as u32, 0), "{vk:?}");
    }
}

#[test]
fn dead_keys_stay_with_the_keyboard() {
    // Letters, digits and the editing keys are translated by the engine; the
    // accent keys are left alone so the layout keeps its own dead-key state.
    let plain = KeyboardState {
        shift: false,
        ctrl: false,
        alt: false,
        win: false,
        caps_lock: false,
    };
    for vk in [
        VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7,
    ] {
        assert!(is_dead_key_position(vk.0 as u32, plain), "{vk:?}");
    }
    for vk in [
        b'A' as u32,
        b'1' as u32,
        VK_SPACE.0 as u32,
        VK_BACK.0 as u32,
    ] {
        assert!(!is_dead_key_position(vk, plain));
    }
    // Shift picks the other accent on the same key, so it stays an accent,
    // while Ctrl turns the key into a shortcut.
    let shifted = KeyboardState {
        shift: true,
        ..plain
    };
    assert!(is_dead_key_position(VK_OEM_1.0 as u32, shifted));
    let controlled = KeyboardState {
        ctrl: true,
        ..plain
    };
    assert!(!is_dead_key_position(VK_OEM_1.0 as u32, controlled));
}
