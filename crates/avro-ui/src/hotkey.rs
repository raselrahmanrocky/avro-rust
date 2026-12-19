//! Keyboard hotkeys: the setting format, display text, capture rules and
//! conflicts, ported from the original's `uKeyboardMacro.pas`,
//! `KeyboardHook.pas` and `uAvroHotKey.pas`.
//!
//! A hotkey setting is stored in the canonical uppercase, no-spaces form the
//! original's registry uses (`CTRL+ALT+T`, `F9`, `CTRL+SPACE`); an empty string
//! is "None". Parsing and display are tolerant of spaces and case, so the
//! dialog's "Ctrl + Alt + T" text and older profile values both read back.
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

/// The key's display name and whether it may stand alone without modifiers.
struct KeyMeta {
    name: &'static str,
    bare: bool,
}

const LETTER_KEYS: [&str; 26] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S",
    "T", "U", "V", "W", "X", "Y", "Z",
];
const DIGIT_KEYS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
const F_KEYS: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];
const NUM_KEYS: [&str; 10] = [
    "Num 0", "Num 1", "Num 2", "Num 3", "Num 4", "Num 5", "Num 6", "Num 7", "Num 8", "Num 9",
];

/// Display name and bare-key rule for a virtual-key code.
fn key_meta(vk: u16) -> Option<KeyMeta> {
    let meta = |name: &'static str, bare: bool| Some(KeyMeta { name, bare });
    match vk {
        0x08 => meta("Backspace", false),
        0x09 => meta("Tab", false),
        0x0D => meta("Enter", false),
        0x14 => meta("CapsLock", false),
        0x1B => meta("Esc", false),
        0x20 => meta("Space", false),
        0x21 => meta("PageUp", true),
        0x22 => meta("PageDown", true),
        0x23 => meta("End", true),
        0x24 => meta("Home", true),
        0x25 => meta("Left", true),
        0x26 => meta("Up", true),
        0x27 => meta("Right", true),
        0x28 => meta("Down", true),
        0x2D => meta("Insert", true),
        0x2E => meta("Delete", false),
        0x30..=0x39 => meta(DIGIT_KEYS[usize::from(vk - 0x30)], false),
        0x41..=0x5A => meta(LETTER_KEYS[usize::from(vk - 0x41)], false),
        0x5D => meta("Menu", false),
        0x60..=0x69 => meta(NUM_KEYS[usize::from(vk - 0x60)], true),
        0x6A => meta("Num *", true),
        0x6B => meta("Num Plus", true),
        0x6C => meta("Num Sep", true),
        0x6D => meta("Num -", true),
        0x6E => meta("Num .", true),
        0x6F => meta("Num /", true),
        0x70..=0x87 => meta(F_KEYS[usize::from(vk - 0x70)], true),
        0xBA => meta(";", false),
        0xBB => meta("=", false),
        0xBC => meta(",", false),
        0xBD => meta("-", false),
        0xBE => meta(".", false),
        0xBF => meta("/", false),
        0xC0 => meta("`", false),
        0xDB => meta("[", false),
        0xDC => meta("\\", false),
        0xDD => meta("]", false),
        0xDE => meta("'", false),
        _ => None,
    }
}

/// Parses a single key name (not a modifier) into its virtual-key code.
fn parse_key(name: &str) -> Option<u16> {
    let compact: String = name
        .trim()
        .chars()
        .filter(|character| !character.is_whitespace() && *character != '_')
        .map(|character| character.to_ascii_uppercase())
        .collect();
    if compact.is_empty() {
        return None;
    }

    if let Some(rest) = compact
        .strip_prefix("NUMPAD")
        .or_else(|| compact.strip_prefix("NUM"))
    {
        return match rest {
            "0" => Some(0x60),
            "1" => Some(0x61),
            "2" => Some(0x62),
            "3" => Some(0x63),
            "4" => Some(0x64),
            "5" => Some(0x65),
            "6" => Some(0x66),
            "7" => Some(0x67),
            "8" => Some(0x68),
            "9" => Some(0x69),
            "*" | "MULTIPLY" | "STAR" => Some(0x6A),
            "PLUS" | "ADD" => Some(0x6B),
            "SEP" | "SEPARATOR" => Some(0x6C),
            "-" | "SUBTRACT" => Some(0x6D),
            "." | "DECIMAL" | "DELETE" => Some(0x6E),
            "/" | "DIVIDE" => Some(0x6F),
            _ => None,
        };
    }

    if compact.len() == 1 {
        let character = compact.as_bytes()[0];
        if character.is_ascii_uppercase() {
            return Some(u16::from(character));
        }
        if character.is_ascii_digit() {
            return Some(u16::from(character));
        }
        return match character {
            b';' => Some(0xBA),
            b'=' => Some(0xBB),
            b',' => Some(0xBC),
            b'-' => Some(0xBD),
            b'.' => Some(0xBE),
            b'/' => Some(0xBF),
            b'`' => Some(0xC0),
            b'[' => Some(0xDB),
            b'\\' => Some(0xDC),
            b']' => Some(0xDD),
            b'\'' => Some(0xDE),
            _ => None,
        };
    }

    if let Some(number) = compact
        .strip_prefix('F')
        .and_then(|digits| digits.parse::<u16>().ok())
        && (1..=24).contains(&number)
    {
        return Some(0x70 + number - 1);
    }

    match compact.as_str() {
        "BACKSPACE" => Some(0x08),
        "TAB" => Some(0x09),
        "ENTER" | "RETURN" => Some(0x0D),
        "CAPSLOCK" => Some(0x14),
        "ESC" | "ESCAPE" => Some(0x1B),
        "SPACE" | "SPACEBAR" => Some(0x20),
        "PAGEUP" | "PGUP" => Some(0x21),
        "PAGEDOWN" | "PGDN" => Some(0x22),
        "END" => Some(0x23),
        "HOME" => Some(0x24),
        "LEFT" | "ARROWLEFT" | "LEFTARROW" => Some(0x25),
        "UP" | "ARROWUP" | "UPARROW" => Some(0x26),
        "RIGHT" | "ARROWRIGHT" | "RIGHTARROW" => Some(0x27),
        "DOWN" | "ARROWDOWN" | "DOWNARROW" => Some(0x28),
        "INSERT" | "INS" => Some(0x2D),
        "DELETE" | "DEL" => Some(0x2E),
        "MENU" | "CONTEXTMENU" | "APPS" => Some(0x5D),
        "SEMICOLON" => Some(0xBA),
        "EQUALS" | "EQUAL" => Some(0xBB),
        "COMMA" => Some(0xBC),
        "MINUS" => Some(0xBD),
        "PERIOD" => Some(0xBE),
        "SLASH" => Some(0xBF),
        "BACKTICK" | "GRAVE" => Some(0xC0),
        "LBRACKET" | "LEFTBRACKET" => Some(0xDB),
        "BACKSLASH" => Some(0xDC),
        "RBRACKET" | "RIGHTBRACKET" => Some(0xDD),
        "QUOTE" | "APOSTROPHE" => Some(0xDE),
        _ => None,
    }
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

    /// The canonical stored setting (`CTRL+ALT+T`).
    #[must_use]
    pub fn canonical(self) -> String {
        let key = key_meta(self.key).map_or_else(
            || format!("VK{}", self.key),
            |meta| meta.name.to_ascii_uppercase(),
        );
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("CTRL");
        }
        if self.alt {
            parts.push("ALT");
        }
        if self.shift {
            parts.push("SHIFT");
        }
        if self.win {
            parts.push("WIN");
        }
        parts.push(&key);
        parts.join("+")
    }

    /// The display text the dialog paints (`Ctrl + Alt + T`).
    #[must_use]
    pub fn display(self) -> String {
        let key = key_meta(self.key)
            .map_or_else(|| format!("VK{}", self.key), |meta| meta.name.to_owned());
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.win {
            parts.push("Win");
        }
        parts.push(&key);
        parts.join(" + ")
    }

    /// Whether this key and modifier set is exactly the one pressed.
    #[must_use]
    pub fn matches(self, vk: u16, modifiers: u8) -> bool {
        self.key == vk && self.modifier_mask() == modifiers
    }
}

/// Parses a stored hotkey setting. Empty, `None`, modifier-only and invalid
/// values answer `None`.
#[must_use]
pub fn parse_setting(setting: &str) -> Option<Hotkey> {
    let trimmed = setting.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return None;
    }
    let parts: Vec<&str> = trimmed
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let (key_name, modifier_parts) = parts.split_last()?;
    let key = parse_key(key_name)?;
    let mut hotkey = Hotkey {
        ctrl: false,
        shift: false,
        alt: false,
        win: false,
        key,
    };
    for part in modifier_parts {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => hotkey.ctrl = true,
            "shift" => hotkey.shift = true,
            "alt" | "menu" => hotkey.alt = true,
            "win" | "windows" | "meta" | "super" | "cmd" => hotkey.win = true,
            _ => return None,
        }
    }
    Some(hotkey)
}

/// Normalizes a setting to the canonical stored form. Empty and `None` become
/// the empty string; an invalid value answers `None`.
#[must_use]
pub fn normalize_setting(setting: &str) -> Option<String> {
    let trimmed = setting.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Some(String::new());
    }
    parse_setting(trimmed).map(Hotkey::canonical)
}

/// The text a hotkey field shows: `None` when unset or invalid, otherwise
/// `Ctrl + Alt + T`.
#[must_use]
pub fn display_setting(setting: &str) -> String {
    parse_setting(setting).map_or_else(|| String::from("None"), Hotkey::display)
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

/// What one key press during hotkey capture means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureOutcome {
    /// A modifier-only or unknown key: keep capturing.
    Ignore,
    /// Escape alone: stop capturing and keep the previous value.
    Cancel,
    /// Backspace/Delete alone, or a bare key that may not stand alone.
    Clear,
    /// A complete combination, in canonical stored form.
    Set(String),
}

/// Slint's control-code text for the modifier keys themselves.
fn is_modifier_key_text(text: &str) -> bool {
    matches!(
        text,
        "\u{0010}"
            | "\u{0011}"
            | "\u{0012}"
            | "\u{0013}"
            | "\u{0015}"
            | "\u{0016}"
            | "\u{0017}"
            | "\u{0018}"
    )
}

/// Maps the text a Slint key event carries to a Windows virtual-key code.
fn key_from_text(text: &str) -> Option<u16> {
    if let Some(character) = text.chars().next()
        && text.chars().count() == 1
        && ('\u{F704}'..='\u{F71B}').contains(&character)
    {
        return Some(0x70 + (character as u16 - 0xF704));
    }
    match text {
        "\u{0008}" => return Some(0x08),
        "\t" => return Some(0x09),
        "\n" | "\r" => return Some(0x0D),
        "\u{0014}" => return Some(0x14),
        "\u{001b}" => return Some(0x1B),
        " " => return Some(0x20),
        "\u{007f}" => return Some(0x2E),
        "\u{F700}" => return Some(0x26),
        "\u{F701}" => return Some(0x28),
        "\u{F702}" => return Some(0x25),
        "\u{F703}" => return Some(0x27),
        "\u{F727}" => return Some(0x2D),
        "\u{F729}" => return Some(0x24),
        "\u{F72B}" => return Some(0x23),
        "\u{F72C}" => return Some(0x21),
        "\u{F72D}" => return Some(0x22),
        "\u{F735}" => return Some(0x5D),
        _ => {}
    }
    let mut characters = text.chars();
    let character = characters.next()?;
    if characters.next().is_some() {
        return None;
    }
    if character.is_ascii_alphabetic() {
        return Some(character.to_ascii_uppercase() as u16);
    }
    if character.is_ascii_digit() {
        return Some(character as u16);
    }
    match character {
        ';' | ':' => Some(0xBA),
        '=' | '+' => Some(0xBB),
        ',' | '<' => Some(0xBC),
        '-' | '_' => Some(0xBD),
        '.' | '>' => Some(0xBE),
        '/' | '?' => Some(0xBF),
        '`' | '~' => Some(0xC0),
        '[' | '{' => Some(0xDB),
        '\\' | '|' => Some(0xDC),
        ']' | '}' => Some(0xDD),
        '\'' | '"' => Some(0xDE),
        '!' => Some(0x31),
        '@' => Some(0x32),
        '#' => Some(0x33),
        '$' => Some(0x34),
        '%' => Some(0x35),
        '^' => Some(0x36),
        '&' => Some(0x37),
        '*' => Some(0x38),
        '(' => Some(0x39),
        ')' => Some(0x30),
        _ => None,
    }
}

/// Applies the original capture rules to one key event from a hotkey field.
///
/// * modifier keys and unknown keys are ignored so capture keeps going;
/// * Escape alone cancels; Backspace/Delete alone clears;
/// * a key without modifiers must be a bare hotkey key (F-keys, navigation,
///   Insert, or number pad), otherwise the field clears;
/// * a combination is returned in canonical stored form.
#[must_use]
pub fn capture(text: &str, ctrl: bool, alt: bool, shift: bool, win: bool) -> CaptureOutcome {
    if text.is_empty() || is_modifier_key_text(text) {
        return CaptureOutcome::Ignore;
    }
    let Some(vk) = key_from_text(text) else {
        return CaptureOutcome::Ignore;
    };
    let has_modifiers = ctrl || alt || shift || win;
    if !has_modifiers {
        if vk == 0x1B {
            return CaptureOutcome::Cancel;
        }
        if vk == 0x08 || vk == 0x2E {
            return CaptureOutcome::Clear;
        }
        if !key_meta(vk).is_some_and(|meta| meta.bare) {
            return CaptureOutcome::Clear;
        }
    }
    if key_meta(vk).is_none() {
        return CaptureOutcome::Ignore;
    }
    let hotkey = Hotkey {
        ctrl,
        shift,
        alt,
        win,
        key: vk,
    };
    CaptureOutcome::Set(hotkey.canonical())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_settings_round_trip_through_every_form() {
        for (stored, display) in [
            ("F9", "F9"),
            ("F12", "F12"),
            ("CTRL+SPACE", "Ctrl + Space"),
            ("CTRL+ALT+T", "Ctrl + Alt + T"),
            ("CTRL+SHIFT+F11", "Ctrl + Shift + F11"),
            ("ALT+SHIFT+L", "Alt + Shift + L"),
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
    fn capture_records_combinations_and_special_keys() {
        assert_eq!(
            capture("\u{F70C}", false, false, false, false),
            CaptureOutcome::Set("F9".into())
        );
        assert_eq!(
            capture("\u{F70F}", false, false, false, false),
            CaptureOutcome::Set("F12".into())
        );
        assert_eq!(
            capture(" ", true, false, false, false),
            CaptureOutcome::Set("CTRL+SPACE".into())
        );
        assert_eq!(
            capture("t", true, true, false, false),
            CaptureOutcome::Set("CTRL+ALT+T".into())
        );
        assert_eq!(
            capture("A", false, false, true, false),
            CaptureOutcome::Set("SHIFT+A".into())
        );
        assert_eq!(
            capture("!", false, false, true, false),
            CaptureOutcome::Set("SHIFT+1".into())
        );
        assert_eq!(
            capture("\u{F700}", false, false, false, false),
            CaptureOutcome::Set("UP".into())
        );
        assert_eq!(
            capture("\u{F70F}", false, false, true, false),
            CaptureOutcome::Set("SHIFT+F12".into())
        );
        assert_eq!(
            capture("\u{1b}", false, false, true, false),
            CaptureOutcome::Set("SHIFT+ESC".into())
        );
    }

    #[test]
    fn capture_cancel_clear_and_ignore_follow_the_original_rules() {
        assert_eq!(
            capture("\u{1b}", false, false, false, false),
            CaptureOutcome::Cancel
        );
        assert_eq!(
            capture("\u{8}", false, false, false, false),
            CaptureOutcome::Clear
        );
        assert_eq!(
            capture("\u{7f}", false, false, false, false),
            CaptureOutcome::Clear
        );
        assert_eq!(
            capture("a", false, false, false, false),
            CaptureOutcome::Clear
        );
        assert_eq!(
            capture("1", false, false, false, false),
            CaptureOutcome::Clear
        );
        assert_eq!(
            capture(";", false, false, false, false),
            CaptureOutcome::Clear
        );
        assert_eq!(
            capture("\u{11}", true, false, false, false),
            CaptureOutcome::Ignore
        );
        assert_eq!(
            capture("", false, false, false, false),
            CaptureOutcome::Ignore
        );
        assert_eq!(
            capture("Ctrl + Alt + ", false, false, false, false),
            CaptureOutcome::Ignore
        );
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
