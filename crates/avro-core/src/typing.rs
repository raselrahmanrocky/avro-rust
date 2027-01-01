//! Machinery both layout engines share: the look-back window, the settings, and
//! the one-diff rule.
//!
//! `clsGenericLayoutModern` and `clsGenericLayoutOld` differ in how a keystroke
//! becomes text, not in how text is held: both keep the last 100 characters,
//! both report the difference between what is on screen and what should be, and
//! both read the same five settings. Keeping that in one place means a change to
//! the window or to the diff rule cannot make the two engines disagree.

use avro_layout::keymap::{KeyState, Settings as KeySettings};

use crate::chars::{
    B_AA, B_AAKAR, B_CHANDRA, B_E, B_EKAR, B_I, B_II, B_IIKAR, B_IKAR, B_LENGTH_MARK, B_O, B_OI,
    B_OIKAR, B_OKAR, B_OU, B_OUKAR, B_RRI, B_RRIKAR, B_U, B_UKAR, B_UU, B_UUKAR, is_kar,
    is_pure_consonant,
};
use std::sync::Arc;

use avro_ansi::mapping::Mapping;

use crate::{Edit, KeyEvent};

/// The size of the look-back window (`TrackL` in the Pascal).
pub const TRACK_LEN: usize = 100;

/// The ANSI mapping a session types with (R-D21).
///
/// The default is the compiled-in table, which is what the app uses until the
/// user picks a version file; loading one of the shipped `Ansi V1` … `Ansi V7`
/// files replaces the whole glyph table and the rules that shape it. It is held
/// behind an [`Arc`] so copying it (a settings change, a second engine) is
/// cheap.
#[derive(Debug, Clone)]
pub struct AnsiMapping(Arc<Mapping>);

impl Default for AnsiMapping {
    fn default() -> Self {
        Self(Arc::new(Mapping::builtin().clone()))
    }
}

impl AnsiMapping {
    /// A mapping a caller already parsed.
    #[must_use]
    pub fn new(mapping: Mapping) -> Self {
        Self(Arc::new(mapping))
    }

    /// The compiled-in table (`Bijoy 2000`).
    #[must_use]
    pub fn builtin() -> Self {
        Self::default()
    }

    /// The mapping itself.
    #[must_use]
    pub fn mapping(&self) -> &Mapping {
        &self.0
    }

    /// Converts `text` to ANSI with this table.
    ///
    /// Both engines convert through here and nowhere else; a shell that wants
    /// to convert a doc's text uses the same call, so the two cannot drift.
    #[must_use]
    pub fn convert(&self, text: &str) -> String {
        avro_ansi::delphi::convert_engine_with(self, text)
    }
}

impl std::ops::Deref for AnsiMapping {
    type Target = Mapping;

    fn deref(&self) -> &Mapping {
        &self.0
    }
}

impl From<&AnsiMapping> for AnsiMapping {
    fn from(mapping: &AnsiMapping) -> Self {
        mapping.clone()
    }
}

impl std::fmt::Display for AnsiMapping {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0.encoding)
    }
}

/// The reph key's value: `র` + hasanta.
pub(crate) const REPH: &str = "\u{09B0}\u{09CD}";

/// The `্য` key's value: hasanta + `য`.
pub(crate) const Z_PHALA: &str = "\u{09CD}\u{09AF}";

pub(crate) const VK_BACK: u32 = 0x08;
pub(crate) const VK_TAB: u32 = 0x09;
pub(crate) const VK_RETURN: u32 = 0x0D;
pub(crate) const VK_ESCAPE: u32 = 0x1B;
pub(crate) const VK_SPACE: u32 = 0x20;

/// The user settings both engines read.
///
/// The defaults are the ones `uRegistrySettings.pas` writes on a first run
/// (lines 289–305): every switch on, `OutputIsBijoy = 'No'`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypingSettings {
    /// `VowelFormating`: a kar typed with no consonant in front becomes the
    /// independent vowel.
    pub vowel_formatting: bool,
    /// `AutomaticallyFixChandra`: keep the chandrabindu after the kar instead
    /// of before it.
    pub fix_chandra: bool,
    /// `OldStyleReph`: the reph moves in front of the syllable when it can.
    pub old_style_reph: bool,
    /// `NumPadBangla`: the numpad produces Bengali digits.
    pub numpad_bangla: bool,
    /// `IgnoreCapsLock`: Caps Lock does not shift the layout.
    pub ignore_caps_lock: bool,
}

impl Default for TypingSettings {
    fn default() -> Self {
        Self {
            vowel_formatting: true,
            fix_chandra: true,
            old_style_reph: true,
            numpad_bangla: true,
            ignore_caps_lock: false,
        }
    }
}

impl TypingSettings {
    /// The layout-side key state for one physical keystroke.
    #[must_use]
    pub fn key_state(self, event: &KeyEvent) -> KeyState {
        KeyState {
            shift: event.modifiers.shift,
            caps_lock: event.modifiers.caps_lock,
            // Windows reports AltGr as Control+Alt; the shell sets both.
            alt_gr: event.modifiers.alt && event.modifiers.ctrl,
            settings: KeySettings {
                numpad_bangla: self.numpad_bangla,
                ignore_caps_lock: self.ignore_caps_lock,
            },
        }
    }
}

/// The text an engine is building: what is on screen plus the window.
#[derive(Debug, Clone)]
pub(crate) struct Word {
    /// What the engine has put on screen for the word being typed.
    pub(crate) shown: String,
    /// The most recent characters, newest first, padded with `' '`.
    pub(crate) last: [char; TRACK_LEN],
}

impl Default for Word {
    fn default() -> Self {
        Self {
            shown: String::new(),
            last: [' '; TRACK_LEN],
        }
    }
}

impl Word {
    pub(crate) fn len(&self) -> usize {
        self.shown.chars().count()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// The newest character, or `' '` at the start of a word — the padding the
    /// Pascal array always has.
    pub(crate) fn last_char(&self) -> char {
        self.last[0]
    }

    /// The `n`-th most recent character, 1-based; `' '` past the window.
    pub(crate) fn nth(&self, n: usize) -> char {
        if n == 0 || n > TRACK_LEN {
            ' '
        } else {
            self.last[n - 1]
        }
    }

    /// Pushes text into the window, newest last (`SetLastChar`).
    pub(crate) fn push(&mut self, text: &str) {
        for ch in text.chars() {
            self.last.rotate_right(1);
            self.last[0] = ch;
        }
    }

    /// Drops `n` characters from the tail: the buffer and the window
    /// (`InternalBackspace` + `DeleteLastCharSteps_Ex`).
    pub(crate) fn backspace(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        let keep = self.len().saturating_sub(n);
        let cut = self
            .shown
            .char_indices()
            .nth(keep)
            .map_or(self.shown.len(), |(at, _)| at);
        self.shown.truncate(cut);

        for _ in 0..n.min(TRACK_LEN) {
            self.last.rotate_left(1);
            self.last[TRACK_LEN - 1] = ' ';
        }
    }

    pub(crate) fn reset(&mut self) {
        self.shown.clear();
        self.last = [' '; TRACK_LEN];
    }

    /// The characters in front of position `i`, oldest first — the `for J := I
    /// downto 1` loop of `InsertReph`.
    pub(crate) fn tail_from(&self, i: usize) -> String {
        let mut out = String::new();
        for j in (1..=i).rev() {
            out.push(self.nth(j));
        }
        out
    }
}

/// The single diff for one keystroke: erase the mismatched tail of what was on
/// screen, type what replaced it (`ParseAndSendNow`).
pub(crate) fn diff(previous: &str, new: &str) -> Edit {
    let mut matched = 0usize;
    for (old, fresh) in previous.chars().zip(new.chars()) {
        if old == fresh {
            matched += 1;
        } else {
            break;
        }
    }

    let erase: u32 = previous
        .chars()
        .skip(matched)
        .map(|ch| ch.len_utf16() as u32)
        .sum();
    let insert: String = new.chars().skip(matched).collect();

    if erase == 0 && insert.is_empty() {
        Edit::noop()
    } else {
        Edit::replace(erase, insert)
    }
}

/// `InsertKar`: places a kar, fixing the chandrabindu order first.
///
/// With `AutomaticallyFixChandra` on, a chandrabindu already in the buffer stays
/// *after* the kar (`কঁ` + `ো` → `কোঁ`), the O/OU ligature replaces an e-kar
/// instead of stacking on it, and a second kar does not stack at all.
pub(crate) fn insert_kar(word: &mut Word, fix_chandra: bool, kar: char) -> String {
    if !fix_chandra || word.last_char() != B_CHANDRA {
        return String::from(kar);
    }

    // E-kar + chandrabindu + AA/OU/length mark: the kar becomes the ligature
    // and the chandrabindu follows it.
    if word.nth(2) == B_EKAR && (kar == B_AAKAR || kar == B_OUKAR || kar == B_LENGTH_MARK) {
        word.backspace(2);
        let mut out = String::from(if kar == B_AAKAR { B_OKAR } else { B_OUKAR });
        out.push(B_CHANDRA);
        return out;
    }

    // A different kar before the chandrabindu is replaced, not stacked.
    if is_kar(word.nth(2)) {
        return String::from(kar);
    }

    // Consonant + chandrabindu: the kar goes in front of it.
    if is_pure_consonant(word.nth(2)) {
        word.backspace(1);
        let mut out = String::from(kar);
        out.push(B_CHANDRA);
        return out;
    }

    word.backspace(1);
    let mut out = String::from(kar);
    out.push(B_CHANDRA);
    out
}

/// A key whose only value is one character, if that is what the layout gives.
pub(crate) fn single_char(key: Option<&str>) -> Option<char> {
    let mut chars = key?.chars();
    let first = chars.next()?;
    chars.next().is_none().then_some(first)
}

/// `্` + kar → the independent vowel the kar belongs to.
pub(crate) fn hasanta_vowel(kar: char) -> Option<char> {
    match kar {
        B_AAKAR => Some(B_AA),
        B_IKAR => Some(B_I),
        B_IIKAR => Some(B_II),
        B_UKAR => Some(B_U),
        B_UUKAR => Some(B_UU),
        B_RRIKAR => Some(B_RRI),
        B_EKAR => Some(B_E),
        B_OIKAR => Some(B_OI),
        B_OKAR => Some(B_O),
        B_OUKAR => Some(B_OU),
        _ => None,
    }
}

/// The independent vowel a kar becomes at a word boundary. `ৗ` is the second
/// half of `ৌ` in some layouts' OU key, so it maps there too.
pub(crate) fn independent_vowel(kar: char) -> Option<char> {
    hasanta_vowel(kar).or_else(|| (kar == B_LENGTH_MARK).then_some(B_OU))
}

/// Shift, Control, Alt, Caps Lock and the Windows keys are modifiers, not text.
pub(crate) fn is_ignorable_modifier_key(vk: u32) -> bool {
    matches!(
        vk,
        0x10 | 0x11 | 0x12 | 0x14 | 0x5B | 0x5C | 0xA0 | 0xA1 | 0xA2 | 0xA3 | 0xA4 | 0xA5
    )
}

/// `IsCaretMovingKey`: after these, what sits behind the caret is no longer the
/// text the engine committed.
pub(crate) fn is_caret_moving_key(vk: u32) -> bool {
    matches!(
        vk,
        0x25 | 0x26 | 0x27 | 0x28 | 0x24 | 0x23 | 0x21 | 0x22 | 0x2E | 0x2D | 0x1B
    )
}
