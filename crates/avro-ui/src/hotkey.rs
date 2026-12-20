//! Keyboard hotkeys: the setting format, display text, capture rules and
//! conflicts, ported from the original's `uKeyboardMacro.pas`,
//! `KeyboardHook.pas` and `uAvroHotKey.pas`.
//!
//! A hotkey setting is stored in the canonical uppercase, no-spaces form
//! (`CTRL+ALT+T`, `F9`, `CTRL+SPACE`); an empty string is "None". Parsing and
//! display are tolerant of spaces and case, so the dialog's "Ctrl + Alt + T"
//! text and older profile values both read back.
//! Virtual-key codes are the Windows values, kept here without a platform
//! dependency so every rule is testable on any target.

/// Control modifier bit.
pub const MOD_CTRL: u8 = 0x01;
/// Shift modifier bit.
pub const MOD_SHIFT: u8 = 0x02;
/// Alt modifier bit.
pub const MOD_ALT: u8 = 0x04;
/// Windows key modifier bit.
pub const MOD_WIN: u8 = 0x08;

/// A parsed hotkey: modifiers plus one Windows virtual-key code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    /// Ctrl is held.
    pub ctrl: bool,
    /// Shift is held.
    pub shift: bool,
    /// Alt is held.
    pub alt: bool,
    /// Windows key is held.
    pub win: bool,
    /// The main key's Windows virtual-key code.
    pub key: u16,
}

/// The key's display name, exactly as `VirtualKeyToStr` in the original.
///
/// Only F1..F12 have names; every other code takes the `VK<number>` form the
/// original produces.
#[must_use]
pub fn virtual_key_to_str(vk: u16) -> String {
    let vk = vk as u8;
    let name = match vk {
        0x08 => "Backspace".to_owned(),
        0x14 => "CapsLock".to_owned(),
        0x20 => "Space".to_owned(),
        0x30..=0x39 => char::from(vk).to_string(),
        0x41..=0x5A => char::from(vk).to_string(),
        0x5D => "Menu".to_owned(),
        0x70 => "F1".to_owned(),
        0x71 => "F2".to_owned(),
        0x72 => "F3".to_owned(),
        0x73 => "F4".to_owned(),
        0x74 => "F5".to_owned(),
        0x75 => "F6".to_owned(),
        0x76 => "F7".to_owned(),
        0x77 => "F8".to_owned(),
        0x78 => "F9".to_owned(),
        0x79 => "F10".to_owned(),
        0x7A => "F11".to_owned(),
        0x7B => "F12".to_owned(),
        0x0D => "Enter".to_owned(),
        0x1B => "Esc".to_owned(),
        0x09 => "Tab".to_owned(),
        0x2E => "Delete".to_owned(),
        0x2D => "Insert".to_owned(),
        0x24 => "Home".to_owned(),
        0x23 => "End".to_owned(),
        0x21 => "PageUp".to_owned(),
        0x22 => "PageDown".to_owned(),
        0x26 => "Up".to_owned(),
        0x28 => "Down".to_owned(),
        0x25 => "Left".to_owned(),
        0x27 => "Right".to_owned(),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x6A => "Num *".to_owned(),
        0x6B => "Num Plus".to_owned(),
        0x6C => "Num Sep".to_owned(),
        0x6D => "Num -".to_owned(),
        0x6E => "Num .".to_owned(),
        0x6F => "Num /".to_owned(),
        0xBA => ";".to_owned(),
        0xBB => "=".to_owned(),
        0xBC => ",".to_owned(),
        0xBD => "-".to_owned(),
        0xBE => ".".to_owned(),
        0xBF => "/".to_owned(),
        0xC0 => "`".to_owned(),
        0xDB => "[".to_owned(),
        0xDC => "\\".to_owned(),
        0xDD => "]".to_owned(),
        0xDE => "'".to_owned(),
        _ => format!("VK{vk}"),
    };
    name
}

/// Parses one key name into its virtual-key code, using the original
/// `StrToVirtualKey` table. Unknown text answers `None` (the original's 0).
#[must_use]
pub fn str_to_virtual_key(name: &str) -> Option<u16> {
    let upper = name.trim().to_uppercase();
    let key = match upper.as_str() {
        "BACKSPACE" => 0x08,
        "CAPSLOCK" => 0x14,
        "SPACE" => 0x20,
        "MENU" => 0x5D,
        "ENTER" => 0x0D,
        "ESC" => 0x1B,
        "TAB" => 0x09,
        "DELETE" => 0x2E,
        "INSERT" => 0x2D,
        "HOME" => 0x24,
        "END" => 0x23,
        "PAGEUP" => 0x21,
        "PAGEDOWN" => 0x22,
        "UP" => 0x26,
        "DOWN" => 0x28,
        "LEFT" => 0x25,
        "RIGHT" => 0x27,
        "NUM *" => 0x6A,
        "NUM PLUS" | "NUM +" => 0x6B,
        "NUM SEP" | "NUM SEPARATOR" => 0x6C,
        "NUM -" | "NUM SUBTRACT" => 0x6D,
        "NUM ." | "NUM DECIMAL" => 0x6E,
        "NUM /" | "NUM DIVIDE" => 0x6F,
        "F1" => 0x70,
        "F2" => 0x71,
        "F3" => 0x72,
        "F4" => 0x73,
        "F5" => 0x74,
        "F6" => 0x75,
        "F7" => 0x76,
        "F8" => 0x77,
        "F9" => 0x78,
        "F10" => 0x79,
        "F11" => 0x7A,
        "F12" => 0x7B,
        ";" => 0xBA,
        "=" => 0xBB,
        "," => 0xBC,
        "-" => 0xBD,
        "." => 0xBE,
        "/" => 0xBF,
        "`" => 0xC0,
        "[" => 0xDB,
        "\\" => 0xDC,
        "]" => 0xDD,
        "'" => 0xDE,
        _ => {
            if upper.len() == 5 && upper.starts_with("NUM ") {
                let digit = upper.as_bytes()[4];
                if digit.is_ascii_digit() {
                    0x60 + u16::from(digit - b'0')
                } else {
                    0
                }
            } else if upper.len() == 1 {
                let byte = upper.as_bytes()[0];
                if byte.is_ascii_digit() || byte.is_ascii_uppercase() {
                    u16::from(byte)
                } else {
                    0
                }
            } else {
                0
            }
        }
    };
    (key != 0).then_some(key)
}

/// The keys that may be recorded as a bare hotkey with no modifier held,
/// exactly as `IsBareHotkeyKey` in the original.
#[must_use]
pub fn is_bare_hotkey_key(vk: u16) -> bool {
    (0x70..=0x7B).contains(&vk)
        || (0x21..=0x28).contains(&vk)
        || vk == 0x2D
        || (0x60..=0x6F).contains(&vk)
}

/// Whether a virtual-key code is one of the modifier keys the capture watcher
/// treats specially.
#[must_use]
pub fn is_modifier_vk(vk: u16) -> bool {
    matches!(
        vk,
        0x11 | 0xA2 | 0xA3 | 0x10 | 0xA0 | 0xA1 | 0x12 | 0xA4 | 0xA5 | 0x5B | 0x5C
    )
}

/// The modifier family bit for a keyboard hook's virtual-key code.
#[must_use]
pub fn modifier_bit(vk: u32) -> Option<u8> {
    match vk {
        0x11 | 0xA2 | 0xA3 => Some(MOD_CTRL),
        0x10 | 0xA0 | 0xA1 => Some(MOD_SHIFT),
        0x12 | 0xA4 | 0xA5 => Some(MOD_ALT),
        0x5B | 0x5C => Some(MOD_WIN),
        _ => None,
    }
}

/// The original's `NormalizeHotkeyVk`: a numpad key stays a numpad key even
/// when Windows reports it as the shared navigation key (NumLock off or Shift
/// overrides NumLock); the hardware scan code tells them apart.
#[must_use]
pub fn normalize_hotkey_vk(vk: u32, scan_code: u32, extended: bool) -> u16 {
    let vk = u16::try_from(vk).unwrap_or(0);
    if extended {
        return vk;
    }
    if (0x60..=0x6F).contains(&vk) {
        return vk;
    }
    match scan_code {
        0x47 => 0x67,
        0x48 => 0x68,
        0x49 => 0x69,
        0x4B => 0x64,
        0x4C => 0x65,
        0x4D => 0x66,
        0x4F => 0x61,
        0x50 => 0x62,
        0x51 => 0x63,
        0x52 => 0x60,
        0x53 => 0x6E,
        _ => vk,
    }
}

/// The live pressed-modifier text the original builds in the hook, e.g.
/// `"Ctrl + Alt + "`. The order is always Ctrl, Shift, Alt, Win.
#[must_use]
pub fn modifier_prefix(mask: u8) -> String {
    let mut text = String::new();
    if mask & MOD_CTRL != 0 {
        text.push_str("Ctrl + ");
    }
    if mask & MOD_SHIFT != 0 {
        text.push_str("Shift + ");
    }
    if mask & MOD_ALT != 0 {
        text.push_str("Alt + ");
    }
    if mask & MOD_WIN != 0 {
        text.push_str("Win + ");
    }
    text
}

/// Whether a setting text means "no hotkey" in the original's `SetSetting`.
fn is_clear_text(text: &str) -> bool {
    text.is_empty()
        || text.eq_ignore_ascii_case("NONE")
        || text.eq_ignore_ascii_case("SET SHORTCUT")
        || text.eq_ignore_ascii_case("PRESS ANY KEY...")
}

impl Hotkey {
    /// The modifier mask in the original's bit order.
    #[must_use]
    pub fn modifier_mask(self) -> u8 {
        let mut mask = 0;
        if self.ctrl {
            mask |= MOD_CTRL;
        }
        if self.shift {
            mask |= MOD_SHIFT;
        }
        if self.alt {
            mask |= MOD_ALT;
        }
        if self.win {
            mask |= MOD_WIN;
        }
        mask
    }

    /// The canonical stored setting (`CTRL+ALT+T`), with modifiers in the
    /// original `ModifierMaskToStr` order: Ctrl, Shift, Alt, Win.
    #[must_use]
    pub fn canonical(self) -> String {
        let key = virtual_key_to_str(self.key).to_uppercase();
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("CTRL");
        }
        if self.shift {
            parts.push("SHIFT");
        }
        if self.alt {
            parts.push("ALT");
        }
        if self.win {
            parts.push("WIN");
        }
        parts.push(&key);
        parts.join("+")
    }

    /// The display text the original field paints (`Ctrl + Alt + T`). The
    /// order is Ctrl, Shift, Alt, Win, exactly like `HotkeySettingDisplayText`.
    #[must_use]
    pub fn display(self) -> String {
        let mut text = modifier_prefix(self.modifier_mask());
        text.push_str(&virtual_key_to_str(self.key));
        text
    }

    /// Whether this key and modifier set is exactly the one pressed.
    #[must_use]
    pub fn matches(self, vk: u16, modifiers: u8) -> bool {
        self.key == vk && self.modifier_mask() == modifiers
    }
}

/// Parses a stored hotkey setting. Empty, clear phrases, modifier-only and
/// invalid values answer `None`.
#[must_use]
pub fn parse_setting(setting: &str) -> Option<Hotkey> {
    let trimmed = setting.trim();
    if is_clear_text(trimmed) {
        return None;
    }
    let parts: Vec<&str> = trimmed.split('+').map(str::trim).collect();
    let key_name = parts.last()?;
    let key = str_to_virtual_key(key_name)?;
    let mut hotkey = Hotkey {
        ctrl: false,
        shift: false,
        alt: false,
        win: false,
        key,
    };
    for part in &parts[..parts.len().saturating_sub(1)] {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => hotkey.ctrl = true,
            "shift" => hotkey.shift = true,
            "alt" | "menu" => hotkey.alt = true,
            "win" | "windows" | "meta" | "super" | "cmd" => hotkey.win = true,
            _ => {}
        }
    }
    Some(hotkey)
}

/// Normalizes a setting to the canonical stored form. Empty and clear phrases
/// become the empty string; an invalid value answers `None`.
#[must_use]
pub fn normalize_setting(setting: &str) -> Option<String> {
    let trimmed = setting.trim();
    if is_clear_text(trimmed) {
        return Some(String::new());
    }
    parse_setting(trimmed).map(Hotkey::canonical)
}

/// The text a hotkey field shows: `None` when unset, otherwise
/// `Ctrl + Alt + T`. Unparseable text is shown upper-cased, like the original
/// overlay's fallback.
#[must_use]
pub fn display_setting(setting: &str) -> String {
    let trimmed = setting.trim();
    if is_clear_text(trimmed) {
        return String::from("None");
    }
    parse_setting(trimmed).map_or_else(|| trimmed.to_uppercase(), Hotkey::display)
}

/// The field text to show after the hook commits `text` from a capture.
/// Empty or `None` answers empty (the field paints `None`).
#[must_use]
pub fn capture_setting_display(text: &str) -> String {
    let trimmed = text.trim();
    if is_clear_text(trimmed) {
        return String::new();
    }
    parse_setting(trimmed).map_or_else(|| trimmed.to_uppercase(), Hotkey::display)
}

/// The text a menu row shows for a hotkey, or empty when there is none.
#[must_use]
pub fn menu_shortcut(setting: &str) -> String {
    parse_setting(setting)
        .map(Hotkey::display)
        .unwrap_or_default()
}

/// Whether two setting strings name the same key combination.
#[must_use]
pub fn settings_equal(left: &str, right: &str) -> bool {
    match (parse_setting(left), parse_setting(right)) {
        (Some(left), Some(right)) => left == right,
        _ => false,
    }
}

/// What the hook tells the focused field during a capture session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureAction {
    /// Live pressed-modifier text (`"Ctrl + Alt + "`), or empty to restore
    /// the committed value.
    Preview(String),
    /// A finished gesture: empty for Esc (restore focus value), `"None"` to
    /// clear, or the combination text (`"Ctrl + Alt + T"`).
    Commit(String),
}

/// The original's capture state machine, moved out of the hook so it is
/// testable without a keyboard.
///
/// It runs on the hook's key events in the same order as `LLHookBody`:
/// modifier tracking happens first, then the capture branch sees the state
/// after that update (`had_modifier` is the state before it).
#[derive(Debug, Default)]
pub struct CaptureState {
    /// True once the current gesture produced a main key.
    pub committed: bool,
}

impl CaptureState {
    /// A fresh capture session (focus just entered the field).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies one key event while capture is active.
    ///
    /// * `vk` is the normalized virtual key.
    /// * `had_modifier` is whether any modifier was tracked before this event.
    /// * `tracked` is the modifier mask after the event's tracking update.
    /// * `down`/`up` are key-down and key-up events (including system keys).
    #[must_use]
    pub fn handle_key(
        &mut self,
        vk: u16,
        had_modifier: bool,
        tracked: u8,
        down: bool,
        up: bool,
    ) -> Vec<CaptureAction> {
        let mut actions = Vec::new();
        let is_modifier = is_modifier_vk(vk);
        let text = modifier_prefix(tracked);

        if down && is_modifier {
            // A modifier starts a new combination. The synthetic Shift restore
            // Windows sends right after a numpad key (Shift overrides NumLock)
            // must not replace the value the numpad key already committed.
            if !(self.committed && had_modifier) {
                self.committed = false;
                actions.push(CaptureAction::Preview(text));
            }
        } else if up && is_modifier {
            // After a completed combination the stored hotkey stays painted
            // while the modifiers are released; only an unfinished one changes.
            if !self.committed {
                if text.is_empty() {
                    actions.push(CaptureAction::Commit(String::from("None")));
                }
                actions.push(CaptureAction::Preview(text));
            }
        } else if down && !is_modifier {
            let committed = if text.is_empty() && vk == 0x1B {
                // Esc alone: give up and restore the value from before capture.
                String::new()
            } else if text.is_empty() && (vk == 0x08 || vk == 0x2E) {
                String::from("None")
            } else if text.is_empty() && !is_bare_hotkey_key(vk) {
                // No modifier and not a key that may stand alone: no combo.
                String::from("None")
            } else {
                let mut combo = text;
                combo.push_str(&virtual_key_to_str(vk));
                combo
            };
            actions.push(CaptureAction::Commit(committed));
            self.committed = true;
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(state: &mut CaptureState, vk: u16, tracked: u8) -> Vec<CaptureAction> {
        state.handle_key(vk, false, tracked, true, false)
    }

    fn release(state: &mut CaptureState, vk: u16, tracked: u8) -> Vec<CaptureAction> {
        state.handle_key(vk, true, tracked, false, true)
    }

    #[test]
    fn stored_settings_round_trip_through_every_form() {
        for (stored, display) in [
            ("F9", "F9"),
            ("F12", "F12"),
            ("CTRL+SPACE", "Ctrl + Space"),
            ("CTRL+ALT+T", "Ctrl + Alt + T"),
            ("CTRL+SHIFT+F11", "Ctrl + Shift + F11"),
            ("SHIFT+ALT+L", "Shift + Alt + L"),
            ("CTRL+;", "Ctrl + ;"),
            ("CTRL+NUM 7", "Ctrl + Num 7"),
        ] {
            let parsed = parse_setting(stored).unwrap_or_else(|| panic!("{stored} parses"));
            assert_eq!(parsed.canonical(), stored);
            assert_eq!(parsed.display(), display);
            assert_eq!(normalize_setting(display).as_deref(), Some(stored));
        }
    }

    #[test]
    fn parsing_is_tolerant_of_case_and_spacing() {
        assert_eq!(
            normalize_setting("ctrl + alt + t").as_deref(),
            Some("CTRL+ALT+T")
        );
        assert_eq!(normalize_setting("  f12 ").as_deref(), Some("F12"));
        assert_eq!(
            normalize_setting("Ctrl + Shift + F11").as_deref(),
            Some("CTRL+SHIFT+F11")
        );
        assert_eq!(normalize_setting("Win + A").as_deref(), Some("WIN+A"));
        assert_eq!(
            normalize_setting("Control+PageUp").as_deref(),
            Some("CTRL+PAGEUP")
        );
    }

    #[test]
    fn empty_and_none_are_no_hotkey() {
        assert_eq!(parse_setting(""), None);
        assert_eq!(parse_setting("None"), None);
        assert_eq!(normalize_setting("None").as_deref(), Some(""));
        assert_eq!(
            normalize_setting("Set Shortcut").as_deref(),
            Some("")
        );
        assert_eq!(
            normalize_setting("Press any key...").as_deref(),
            Some("")
        );
        assert_eq!(display_setting(""), "None");
        assert_eq!(menu_shortcut(""), "");
    }

    #[test]
    fn modifier_only_or_unknown_settings_are_refused() {
        for bad in [
            "ALT+SHIFT",
            "CTRL+SHIFT",
            "CTRL+ALT+NOTAKEY",
            "HELLO",
            "CTRL+",
        ] {
            assert_eq!(normalize_setting(bad), None, "{bad}");
        }
    }

    #[test]
    fn virtual_key_names_match_the_original() {
        assert_eq!(virtual_key_to_str(0x70), "F1");
        assert_eq!(virtual_key_to_str(0x7B), "F12");
        assert_eq!(virtual_key_to_str(0x7C), "VK124");
        assert_eq!(virtual_key_to_str(0x60), "Num 0");
        assert_eq!(virtual_key_to_str(0x67), "Num 7");
        assert_eq!(virtual_key_to_str(0x6A), "Num *");
        assert_eq!(virtual_key_to_str(0x6B), "Num Plus");
        assert_eq!(virtual_key_to_str(0x6C), "Num Sep");
        assert_eq!(virtual_key_to_str(0x6D), "Num -");
        assert_eq!(virtual_key_to_str(0x6E), "Num .");
        assert_eq!(virtual_key_to_str(0x6F), "Num /");
        assert_eq!(virtual_key_to_str(0xDE), "'");
        assert_eq!(virtual_key_to_str(0x5D), "Menu");
    }

    #[test]
    fn bare_keys_match_the_original_list() {
        for vk in [0x70, 0x7B, 0x21, 0x28, 0x2D, 0x60, 0x6F] {
            assert!(is_bare_hotkey_key(vk), "{vk:#x}");
        }
        for vk in [0x7C, 0x08, 0x0D, 0x20, 0x30, 0x41, 0x2E, 0xBA, 0x1B] {
            assert!(!is_bare_hotkey_key(vk), "{vk:#x}");
        }
    }

    #[test]
    fn live_modifier_preview_uses_the_original_order() {
        assert_eq!(
            modifier_prefix(MOD_CTRL | MOD_ALT),
            "Ctrl + Alt + "
        );
        assert_eq!(
            modifier_prefix(MOD_WIN | MOD_ALT | MOD_SHIFT | MOD_CTRL),
            "Ctrl + Shift + Alt + Win + "
        );
    }

    #[test]
    fn capture_records_combinations_and_special_keys() {
        let mut state = CaptureState::new();
        assert_eq!(
            press(&mut state, 0x78, 0),
            [CaptureAction::Commit(String::from("F9"))]
        );
        assert_eq!(
            press(&mut state, 0x27, 0),
            [CaptureAction::Commit(String::from("Right"))]
        );
        assert_eq!(
            press(&mut state, 0x20, MOD_CTRL),
            [CaptureAction::Commit(String::from("Ctrl + Space"))]
        );
        assert_eq!(
            press(&mut state, 0x54, MOD_CTRL | MOD_ALT),
            [CaptureAction::Commit(String::from("Ctrl + Alt + T"))]
        );
        assert_eq!(
            press(&mut state, 0x41, MOD_SHIFT),
            [CaptureAction::Commit(String::from("Shift + A"))]
        );
        assert_eq!(
            press(&mut state, 0xE2, MOD_CTRL | MOD_SHIFT | MOD_ALT | MOD_WIN),
            [CaptureAction::Commit(String::from(
                "Ctrl + Shift + Alt + Win + VK226"
            ))]
        );
    }

    #[test]
    fn capture_previews_held_modifiers_and_commits_on_the_main_key() {
        let mut state = CaptureState::new();
        // Ctrl down starts a new combination and previews it.
        assert_eq!(
            press(&mut state, 0x11, MOD_CTRL),
            [CaptureAction::Preview(String::from("Ctrl + "))]
        );
        // Alt down adds to the preview.
        assert_eq!(
            press(&mut state, 0x12, MOD_CTRL | MOD_ALT),
            [CaptureAction::Preview(String::from("Ctrl + Alt + "))]
        );
        // Main key commits at once, while modifiers are still held.
        assert_eq!(
            press(&mut state, 0x54, MOD_CTRL | MOD_ALT),
            [CaptureAction::Commit(String::from("Ctrl + Alt + T"))]
        );
        // Releasing modifiers after the commit changes nothing.
        assert_eq!(release(&mut state, 0x11, MOD_ALT), []);
        assert_eq!(release(&mut state, 0x12, 0), []);
    }

    #[test]
    fn releasing_all_modifiers_without_a_main_key_clears_to_none() {
        let mut state = CaptureState::new();
        assert_eq!(
            press(&mut state, 0x10, MOD_SHIFT),
            [CaptureAction::Preview(String::from("Shift + "))]
        );
        assert_eq!(
            release(&mut state, 0x10, 0),
            [
                CaptureAction::Commit(String::from("None")),
                CaptureAction::Preview(String::new())
            ]
        );
        // A second modifier release also previews the empty state.
        let mut state = CaptureState::new();
        press(&mut state, 0x11, MOD_CTRL);
        press(&mut state, 0x12, MOD_CTRL | MOD_ALT);
        assert_eq!(
            release(&mut state, 0x11, MOD_ALT),
            [CaptureAction::Preview(String::from("Alt + "))]
        );
        assert_eq!(
            release(&mut state, 0x12, 0),
            [
                CaptureAction::Commit(String::from("None")),
                CaptureAction::Preview(String::new())
            ]
        );
    }

    #[test]
    fn escape_restores_and_backspace_or_plain_keys_clear() {
        let mut state = CaptureState::new();
        assert_eq!(
            press(&mut state, 0x1B, 0),
            [CaptureAction::Commit(String::new())]
        );
        let mut state = CaptureState::new();
        assert_eq!(
            press(&mut state, 0x08, 0),
            [CaptureAction::Commit(String::from("None"))]
        );
        let mut state = CaptureState::new();
        assert_eq!(
            press(&mut state, 0x2E, 0),
            [CaptureAction::Commit(String::from("None"))]
        );
        let mut state = CaptureState::new();
        assert_eq!(
            press(&mut state, 0x41, 0),
            [CaptureAction::Commit(String::from("None"))]
        );
        // Esc with a modifier is an ordinary combination.
        let mut state = CaptureState::new();
        assert_eq!(
            press(&mut state, 0x1B, MOD_SHIFT),
            [CaptureAction::Commit(String::from("Shift + Esc"))]
        );
    }

    #[test]
    fn numpad_keys_normalize_by_scan_code() {
        assert_eq!(normalize_hotkey_vk(0x24, 0x47, false), 0x67);
        assert_eq!(normalize_hotkey_vk(0x24, 0x47, true), 0x24);
        assert_eq!(normalize_hotkey_vk(0x24, 0x22A, false), 0x24);
        assert_eq!(normalize_hotkey_vk(0x61, 0x00, false), 0x61);
    }

    #[test]
    fn conflicts_compare_parsed_combinations_not_spelling() {
        assert!(settings_equal("Ctrl + Alt + T", "CTRL+ALT+T"));
        assert!(settings_equal("F9", "f9"));
        assert!(!settings_equal("F9", "F12"));
        assert!(!settings_equal("", "None"));
        assert!(!settings_equal("F9", ""));
    }

    #[test]
    fn matching_requires_the_exact_modifier_mask_and_key() {
        let hotkey = parse_setting("CTRL+ALT+T").unwrap();
        assert!(hotkey.matches(0x54, MOD_CTRL | MOD_ALT));
        assert!(!hotkey.matches(0x54, MOD_CTRL));
        assert!(!hotkey.matches(0x54, MOD_CTRL | MOD_ALT | MOD_SHIFT));
        assert!(!hotkey.matches(0x55, MOD_CTRL | MOD_ALT));
    }
}
