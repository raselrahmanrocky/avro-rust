//! The modern typed-layout engine: `clsGenericLayoutModern`.
//!
//! This is the engine a fixed layout (Avro Easy, National Jatiya, Bijoy,
//! Probhat…) runs on. It is a text buffer with a handful of rules on top: the
//! key map supplies a string, the buffer decides where it attaches, and the
//! engine reports the *difference* between what is on screen and what should be
//! there.
//!
//! Three properties of the Pascal original are load-bearing here:
//!
//! 1. **Every key ends in one diff.** `InternalBackspace` never talks to the
//!    host; it shortens the buffer, and `ParseAndSendNow` emits one edit that
//!    erases the mismatched tail of the old text and types what replaced it.
//!    That is why [`Edit`] carries `erase` next to `insert` instead of a list
//!    of operations.
//! 2. **The window is 100 characters.** Kar, reph and conjunct rules look back
//!    a couple of characters, but the Pascal keeps a 100-slot ring so a long
//!    word never runs out; the rules are written against that ring, so the port
//!    keeps the same size and the same `' '` padding (`TrackL`).
//! 3. **`DeadKey` is not read any more.** The Pascal field survives from older
//!    vowel-formation logic, but the branch that tested it was replaced by a
//!    direct "is a consonant in front of the caret *now*" question — the comment
//!    at that block says so. It is therefore not ported: state nothing reads is
//!    exactly what a crash report should not contain.
//!
//! What is **not** ported yet, on purpose:
//!
//! * The ANSI/Bijoy half (`OutputIsBijoy = 'YES'`) needs `clsUnicodeToBijoy2000`
//!   and is a separate work package; [`OutputMode::Ansi`] leaves the engine idle
//!   instead of typing logical-order text into a legacy font.
//! * Loading a layout from disk ([`avro_layout::load_json`] is still unported);
//!   the engine takes a built [`Layout`].

use avro_layout::keymap::{KeyState, Settings as KeySettings};
use avro_layout::{Layout, LayoutError, LayoutId};

use crate::chars::{
    B_AA, B_AAKAR, B_CHANDRA, B_E, B_EKAR, B_HASANTA, B_I, B_II, B_IIKAR, B_IKAR, B_LENGTH_MARK,
    B_O, B_OI, B_OIKAR, B_OKAR, B_OU, B_OUKAR, B_R, B_RRI, B_RRIKAR, B_U, B_UKAR, B_UU, B_UUKAR,
    B_Z, ZWJ, ZWNJ, is_kar, is_pure_consonant,
};
use crate::{Edit, Engine, KeyEvent, OutputMode, Phase};

/// The size of the look-back window (`TrackL` in the Pascal).
///
/// A window, not a limit on word length: the buffer itself is unbounded, the
/// ring only remembers the most recent characters for the attachment rules.
pub const TRACK_LEN: usize = 100;

/// The reph key's value: `র` + hasanta.
const REPH: &str = "\u{09B0}\u{09CD}";
/// The `্য` key's value: hasanta + `য` (the ZWJ/ZWNJ question hangs off it).
const Z_PHALA: &str = "\u{09CD}\u{09AF}";

/// The user settings this engine reads.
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

/// The text the engine is building: what is on screen plus the window.
#[derive(Debug, Clone)]
struct Word {
    /// What the engine has put on screen for the word being typed.
    shown: String,
    /// The most recent characters, newest first, padded with `' '`.
    last: [char; TRACK_LEN],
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
    fn len(&self) -> usize {
        self.shown.chars().count()
    }

    fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// The newest character, or `' '` at the start of a word — the padding the
    /// Pascal array always has.
    fn last_char(&self) -> char {
        self.last[0]
    }

    /// The `n`-th most recent character, 1-based; `' '` past the window.
    fn nth(&self, n: usize) -> char {
        if n == 0 || n > TRACK_LEN {
            ' '
        } else {
            self.last[n - 1]
        }
    }

    /// Pushes text into the window, newest last (`SetLastChar`).
    fn push(&mut self, text: &str) {
        for ch in text.chars() {
            self.last.rotate_right(1);
            self.last[0] = ch;
        }
    }

    /// Drops `n` characters from the tail: the buffer and the window
    /// (`InternalBackspace` + `DeleteLastCharSteps_Ex`).
    fn backspace(&mut self, n: usize) {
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

    fn reset(&mut self) {
        self.shown.clear();
        self.last = [' '; TRACK_LEN];
    }

    /// The characters in front of position `i`, oldest first — the `for J := I
    /// downto 1` loop of `InsertReph`.
    fn tail_from(&self, i: usize) -> String {
        let mut out = String::new();
        for j in (1..=i).rev() {
            out.push(self.nth(j));
        }
        out
    }
}

/// The buffer and the settings: everything that changes while typing.
///
/// It is a separate type from [`ModernEngine`] for one borrow-checker reason: a
/// keystroke reads the layout and mutates the buffer at the same time, and Rust
/// lets two fields of the same value be borrowed that way but not through one
/// `&mut self` method.
#[derive(Debug, Clone, Default)]
struct Core {
    settings: TypingSettings,
    mode: OutputMode,
    word: Word,
    /// What was on screen before the current keystroke (`PrevBanglaT`).
    previous: String,
    /// The committed ledger (`CommittedBanglaT`): text already put behind a
    /// delimiter, newest last, capped at 24 characters.
    committed: String,
    /// Host characters behind the caret that are not in the ledger
    /// (`PendingHostChars`).
    pending_host_chars: usize,
}

impl Core {
    /// `InsertKar`: places a kar, fixing the chandrabindu order first.
    ///
    /// With `AutomaticallyFixChandra` on, a chandrabindu already in the buffer
    /// stays *after* the kar (`কঁ` + `ো` → `কোঁ`), the O/OU ligature replaces an
    /// e-kar instead of stacking on it, and a second kar does not stack at all.
    fn insert_kar(&mut self, kar: char) -> String {
        if !self.settings.fix_chandra || self.word.last_char() != B_CHANDRA {
            return String::from(kar);
        }

        // E-kar + chandrabindu + AA/OU/length mark: the kar becomes the
        // ligature and the chandrabindu follows it.
        if self.word.nth(2) == B_EKAR && (kar == B_AAKAR || kar == B_OUKAR || kar == B_LENGTH_MARK)
        {
            self.word.backspace(2);
            let mut out = String::from(if kar == B_AAKAR { B_OKAR } else { B_OUKAR });
            out.push(B_CHANDRA);
            return out;
        }

        // A different kar before the chandrabindu is replaced, not stacked.
        if is_kar(self.word.nth(2)) {
            return String::from(kar);
        }

        // Consonant + chandrabindu: the kar goes in front of it.
        if is_pure_consonant(self.word.nth(2)) {
            self.word.backspace(1);
            let mut out = String::from(kar);
            out.push(B_CHANDRA);
            return out;
        }

        self.word.backspace(1);
        let mut out = String::from(kar);
        out.push(B_CHANDRA);
        out
    }

    /// `InsertReph`: places a reph, moving it in front of the syllable when
    /// `OldStyleReph` allows it.
    fn insert_reph(&mut self) -> String {
        let mut movable = false;
        if self.settings.old_style_reph {
            if is_pure_consonant(self.word.last_char()) {
                movable = true;
            } else if is_kar(self.word.last_char()) {
                movable = is_pure_consonant(self.word.nth(2));
            } else if self.word.last_char() == B_CHANDRA {
                movable = is_pure_consonant(self.word.nth(2))
                    || (is_kar(self.word.nth(2)) && is_pure_consonant(self.word.nth(3)));
            }
        }

        let mut bare = String::from(B_R);
        bare.push(B_HASANTA);
        if !movable {
            return bare;
        }

        let mut i = 1usize;
        if is_kar(self.word.last_char()) && is_pure_consonant(self.word.nth(i + 1)) {
            i += 1;
        } else if self.word.last_char() == B_CHANDRA {
            if is_pure_consonant(self.word.nth(i + 1)) {
                i += 1;
            } else if is_kar(self.word.nth(i + 1)) && is_pure_consonant(self.word.nth(i + 2)) {
                i += 2;
            }
        }

        loop {
            if self.word.nth(i + 1) == B_HASANTA {
                if is_pure_consonant(self.word.nth(i + 2)) {
                    i += 2;
                } else {
                    let tail = self.word.tail_from(i);
                    self.word.backspace(i);
                    return format!("{bare}{tail}");
                }
            } else {
                let tail = self.word.tail_from(i);
                self.word.backspace(i);
                return format!("{bare}{tail}");
            }
            if i >= TRACK_LEN {
                break;
            }
        }

        bare
    }

    /// `AppendCommitted`: adds to the ledger, capped at 24 characters and never
    /// starting on a combining mark or joiner.
    fn append_committed(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.committed.push_str(text);

        const MAX_COMMITTED: usize = 24;
        if self.committed.chars().count() > MAX_COMMITTED {
            let drop = self.committed.chars().count() - MAX_COMMITTED;
            let cut = self
                .committed
                .char_indices()
                .nth(drop)
                .map_or(self.committed.len(), |(at, _)| at);
            self.committed.drain(..cut);
            while let Some(first) = self.committed.chars().next() {
                if is_kar(first) || first == B_HASANTA || first == ZWJ || first == ZWNJ {
                    let width = first.len_utf8();
                    self.committed.drain(..width);
                } else {
                    break;
                }
            }
        }
    }

    /// Forgets the word: the buffer and the look-back window (`ResetLastChar`).
    fn reset_word(&mut self) {
        self.word.reset();
    }

    /// Emits the single diff for this keystroke: erase the mismatched tail of
    /// what was on screen, type what replaced it (`ParseAndSendNow`).
    fn finish(&mut self) -> Edit {
        let new = std::mem::take(&mut self.word.shown);

        let mut matched = 0usize;
        for (old, fresh) in self.previous.chars().zip(new.chars()) {
            if old == fresh {
                matched += 1;
            } else {
                break;
            }
        }

        let erase: u32 = self
            .previous
            .chars()
            .skip(matched)
            .map(|ch| ch.len_utf16() as u32)
            .sum();
        let insert: String = new.chars().skip(matched).collect();

        self.previous = new.clone();
        self.word.shown = new;

        if erase == 0 && insert.is_empty() {
            Edit::noop()
        } else {
            Edit::replace(erase, insert)
        }
    }

    /// `DoBackspace`, Unicode mode.
    fn do_backspace(&mut self) -> Edit {
        let chars: Vec<char> = self.word.shown.chars().collect();
        let len = chars.len();

        let reph_tail = len >= 3
            && chars[len - 3] == B_R
            && chars[len - 2] == B_HASANTA
            && is_pure_consonant(chars[len - 1]);

        let mut delete = 1usize;
        if !reph_tail {
            if len >= 3
                && (chars[len - 3] == ZWJ || chars[len - 3] == ZWNJ)
                && chars[len - 2] == B_HASANTA
                && chars[len - 1] == B_Z
            {
                delete = 3;
            } else if len >= 2
                && chars[len - 2] == B_HASANTA
                && (chars[len - 1] == B_Z || chars[len - 1] == B_R)
            {
                // `্য` and `্র` are one unit with their hasanta; the Pascal
                // spells them as two branches with the same body.
                delete = 2;
            }
        }

        if len <= delete {
            // A host character sits behind the caret with no word in front of
            // it: the press belongs to the host.
            if self.word.is_empty() && self.pending_host_chars > 0 {
                self.pending_host_chars -= 1;
                if self.committed.ends_with(' ') {
                    self.committed.pop();
                }
                self.reset_word();
                return Edit::noop();
            }

            // Nothing of ours behind the caret but the word just typed: erase it
            // whole. The Pascal leaves the last character to the host's own
            // backspace, which nets out to the same edit.
            let erase: u32 = self
                .word
                .shown
                .chars()
                .map(|ch| ch.len_utf16() as u32)
                .sum();
            self.reset_word();
            self.previous.clear();
            return if erase == 0 {
                Edit::noop()
            } else {
                Edit::replace(erase, "")
            };
        }

        if reph_tail {
            let saved = chars[len - 1];
            self.word.backspace(3);
            self.word.shown.push(saved);
            self.word.push(&String::from(saved));
            return self.finish();
        }

        self.word.backspace(delete);
        self.finish()
    }

    /// `MyProcessVKeyDown`, Unicode mode.
    fn down(&mut self, layout: &Layout, event: KeyEvent) -> Edit {
        // Control, Alt and the Windows key are the host's business: a shortcut
        // must reach the application untouched. AltGr is Control+Alt together.
        if event.modifiers.win || event.modifiers.ctrl != event.modifiers.alt {
            return Edit::noop();
        }
        if is_ignorable_modifier_key(event.vk) {
            return Edit::noop();
        }

        if is_caret_moving_key(event.vk) {
            self.committed.clear();
            self.pending_host_chars = 0;
        }

        self.previous = self.word.shown.clone();

        if event.vk == VK_BACK {
            return self.do_backspace();
        }

        let key = Layout::character_for(layout, event.vk, self.settings.key_state(&event));
        let key = key.filter(|text| !text.is_empty());
        let produced = self.dispatch(event.vk, key);

        match produced {
            Some(text) => {
                if !text.is_empty() {
                    self.word.push(&text);
                    self.word.shown.push_str(&text);
                }
                self.finish()
            }
            None => {
                // Nothing of ours to type: the host inserts its own character.
                self.previous = self.word.shown.clone();
                Edit::noop()
            }
        }
    }

    /// The body of `MyProcessVKeyDown`, with the key map already resolved.
    ///
    /// `None` means "let the host type the key"; `Some` is what the engine puts
    /// in front of the caret instead.
    fn dispatch(&mut self, vk: u32, key: Option<&str>) -> Option<String> {
        let single = single_char(key);
        let text = key.unwrap_or("");

        // E-kar ligature: ে + া → ো, ে + ৌ/ৗ → ৌ. This runs before the
        // vowel-formation block so it wins in both settings.
        if self.word.last_char() == B_EKAR {
            match single {
                Some(ch) if ch == B_AAKAR => {
                    self.word.backspace(1);
                    return Some(self.insert_kar(B_OKAR));
                }
                Some(ch) if ch == B_OUKAR || ch == B_LENGTH_MARK => {
                    self.word.backspace(1);
                    return Some(self.insert_kar(B_OUKAR));
                }
                _ => {}
            }
        }

        // E-kar + chandrabindu + length mark → OU-kar + chandrabindu.
        if self.word.last_char() == B_CHANDRA
            && self.word.nth(2) == B_EKAR
            && single == Some(B_LENGTH_MARK)
        {
            self.word.backspace(2);
            let mut out = String::from(B_OUKAR);
            out.push(B_CHANDRA);
            return Some(out);
        }

        // A length mark only makes sense as the second half of an OU-kar.
        if single == Some(B_LENGTH_MARK)
            && (is_pure_consonant(self.word.last_char())
                || (self.word.last_char() == B_CHANDRA
                    && (is_pure_consonant(self.word.nth(2)) || self.word.nth(2) == B_EKAR)))
        {
            return Some(self.insert_kar(B_OUKAR));
        }

        // Hasanta + kar → independent vowel; hasanta + hasanta → ZWNJ;
        // hasanta + ও/ৗ → the O/OU kar on the consonant before it.
        if self.word.last_char() == B_HASANTA {
            if let Some(ch) = single {
                if ch == B_HASANTA {
                    return Some(String::from(ZWNJ));
                }
                if let Some(vowel) = hasanta_vowel(ch) {
                    self.word.backspace(1);
                    return Some(String::from(vowel));
                }
                if ch == B_O {
                    self.word.backspace(1);
                    return Some(String::from(B_OKAR));
                }
                if ch == B_LENGTH_MARK {
                    self.word.backspace(1);
                    return Some(String::from(B_OUKAR));
                }
            }
        }

        // Automatic vowel formation: a kar with no consonant in front of the
        // caret is the independent vowel, not a kar.
        if self.settings.vowel_formatting {
            let consonant_before = is_pure_consonant(self.word.last_char())
                || (self.word.last_char() == B_CHANDRA
                    && (is_pure_consonant(self.word.nth(2)) || self.word.nth(2) == B_EKAR));
            if !consonant_before {
                if let Some(vowel) = single.and_then(independent_vowel) {
                    return Some(String::from(vowel));
                }
            }
        }

        match vk {
            VK_RETURN | VK_TAB => {
                // The caret leaves the line or the tab stop: nothing of ours
                // sits behind it any more.
                self.committed.clear();
                self.pending_host_chars = 0;
                self.reset_word();
                // The screen keeps what is there; only our memory of it goes.
                None
            }
            VK_SPACE => {
                // The word's glyphs stay on screen as text behind the
                // delimiter; the ledger spells that screen, space included, so
                // a later backspace can erase one unit of it.
                let text = format!("{} ", self.word.shown);
                self.append_committed(&text);
                self.reset_word();
                // Committed: the glyphs stay on screen and the host types the
                // space itself, so this key emits no edit.
                None
            }
            _ => {
                if text == REPH {
                    return Some(self.insert_reph());
                }

                if key.is_none() {
                    // An unmapped key: the word ends here and the host inserts
                    // the key's own character, which the ledger records as the
                    // host's.
                    if !self.word.is_empty() {
                        let shown = std::mem::take(&mut self.word.shown);
                        self.append_committed(&shown);
                        self.word.shown = shown;
                        self.pending_host_chars += 1;
                    }
                    self.reset_word();
                    return None;
                }

                if text == Z_PHALA {
                    if self.word.last_char() == B_R && self.word.nth(2) != B_HASANTA {
                        return Some(format!("{ZWJ}{B_HASANTA}{B_Z}"));
                    }
                    return Some(format!("{B_HASANTA}{B_Z}"));
                }

                if let Some(ch) = single {
                    if is_kar(ch) {
                        return Some(self.insert_kar(ch));
                    }
                }

                Some(text.to_owned())
            }
        }
    }
}

/// A fixed-layout engine.
#[derive(Debug, Clone)]
pub struct ModernEngine {
    layout: Layout,
    core: Core,
}

impl ModernEngine {
    /// An engine on `layout` with the default settings and Unicode output.
    #[must_use]
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            core: Core::default(),
        }
    }

    /// The current settings.
    #[must_use]
    pub fn settings(&self) -> TypingSettings {
        self.core.settings
    }

    /// Replaces the settings; the buffer is kept, because a settings change is
    /// not a typing event.
    pub fn set_settings(&mut self, settings: TypingSettings) {
        self.core.settings = settings;
    }

    /// What the engine believes is on screen for the current word.
    #[must_use]
    pub fn buffer(&self) -> &str {
        &self.core.word.shown
    }

    /// The committed ledger, for tests and crash reports.
    #[must_use]
    pub fn committed(&self) -> &str {
        &self.core.committed
    }
}

const VK_BACK: u32 = 0x08;
const VK_TAB: u32 = 0x09;
const VK_RETURN: u32 = 0x0D;
const VK_SPACE: u32 = 0x20;

/// A key whose only value is one character, if that is what the layout gives.
fn single_char(key: Option<&str>) -> Option<char> {
    let mut chars = key?.chars();
    let first = chars.next()?;
    chars.next().is_none().then_some(first)
}

/// `্` + kar → the independent vowel the kar belongs to.
fn hasanta_vowel(kar: char) -> Option<char> {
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
fn independent_vowel(kar: char) -> Option<char> {
    hasanta_vowel(kar).or_else(|| (kar == B_LENGTH_MARK).then_some(B_OU))
}

/// Shift, Control, Alt, Caps Lock and the Windows keys are modifiers, not text.
fn is_ignorable_modifier_key(vk: u32) -> bool {
    matches!(
        vk,
        0x10 | 0x11 | 0x12 | 0x14 | 0x5B | 0x5C | 0xA0 | 0xA1 | 0xA2 | 0xA3 | 0xA4 | 0xA5
    )
}

/// `IsCaretMovingKey`: after these, what sits behind the caret is no longer the
/// text this engine committed.
fn is_caret_moving_key(vk: u32) -> bool {
    matches!(
        vk,
        0x25 | 0x26 | 0x27 | 0x28 | 0x24 | 0x23 | 0x21 | 0x22 | 0x2E | 0x2D | 0x1B
    )
}

impl Engine for ModernEngine {
    fn key(&mut self, event: KeyEvent) -> Edit {
        if self.core.mode != OutputMode::Unicode {
            // The ANSI half needs `UnicodeToBijoy2000`; typing logical-order
            // text into a legacy font would be worse than doing nothing.
            return Edit::noop();
        }
        match event.phase {
            Phase::Down => self.core.down(&self.layout, event),
            Phase::Up | Phase::Test => Edit::noop(),
        }
    }

    fn reset(&mut self) {
        self.core.reset_word();
        self.core.previous.clear();
        self.core.committed.clear();
        self.core.pending_host_chars = 0;
    }

    fn set_layout(&mut self, layout: LayoutId) -> Result<(), LayoutError> {
        if layout == self.layout.id {
            Ok(())
        } else {
            // Loading a layout is not this engine's job yet: the shell builds
            // one and hands it over.
            Err(LayoutError::UnknownLayout(layout.as_str().to_owned()))
        }
    }

    fn set_mode(&mut self, mode: OutputMode) {
        self.core.mode = mode;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use avro_layout::keymap::{Suffix, legacy_name};

    // The keys these tests type: one per rule, named after the letter key they
    // sit on, so a test reads "type S" instead of `0x53`.
    const KEY_A: u32 = 0x41;
    const KEY_S: u32 = 0x53;
    const KEY_D: u32 = 0x44;
    const KEY_F: u32 = 0x46;
    const KEY_H: u32 = 0x48;
    const KEY_J: u32 = 0x4A;
    const KEY_L: u32 = 0x4C;
    const KEY_NUM_0: u32 = 0x60;

    /// A synthetic layout: one key per character this engine's rules care
    /// about, so a test reads as "type this, expect that".
    fn layout() -> Layout {
        let mut layout = Layout::new("test-modern", "Test");
        let keys: [(u32, Suffix, &str); 12] = [
            (KEY_A, Suffix::Normal, "ক"),
            (KEY_A, Suffix::Shift, "খ"),
            (KEY_S, Suffix::Normal, "্"),
            (KEY_D, Suffix::Normal, "া"),
            (KEY_F, Suffix::Normal, "ে"),
            (0x47, Suffix::Normal, "ি"),
            (KEY_H, Suffix::Normal, "র্"),
            (KEY_J, Suffix::Normal, "ঁ"),
            (0x4B, Suffix::Normal, "ও"),
            (KEY_L, Suffix::Normal, "ৗ"),
            (0x5A, Suffix::Normal, "ৌ"),
            (KEY_NUM_0, Suffix::Numpad, "০"),
        ];
        for (code, suffix, text) in keys {
            let name = legacy_name(code, suffix).expect("every test key is named");
            layout
                .insert_legacy_key(&name, text)
                .expect("every test key is modelled");
        }
        layout
    }

    fn engine() -> ModernEngine {
        ModernEngine::new(layout())
    }

    fn press(engine: &mut ModernEngine, vk: u32) -> Edit {
        engine.key(KeyEvent::key(vk, Phase::Down))
    }

    const KA: &str = "ক";
    const HASANTA: &str = "্";
    const AA: &str = "আ";
    const AAKAR: &str = "া";
    const OKAR: &str = "ো";
    const CHANDRA: &str = "ঁ";
    const OUKAR: &str = "ৌ";
    const REPH: &str = "র্";

    #[test]
    fn a_consonant_after_hasanta_is_appended() {
        let mut engine = engine();
        assert_eq!(press(&mut engine, KEY_A).insert, KA);
        assert_eq!(press(&mut engine, KEY_S).insert, HASANTA);

        let edit = press(&mut engine, KEY_A);
        assert_eq!(edit.erase, 0, "a conjunct only appends");
        assert_eq!(edit.insert, KA);
        assert_eq!(engine.buffer(), format!("{KA}{HASANTA}{KA}"));
    }

    #[test]
    fn an_e_kar_and_an_aa_kar_become_an_o_kar() {
        let mut engine = engine();
        press(&mut engine, KEY_A);
        press(&mut engine, KEY_F);

        let edit = press(&mut engine, KEY_D);
        assert_eq!(edit.erase, 1, "the e-kar is replaced, not stacked");
        assert_eq!(edit.insert, OKAR);
        assert_eq!(engine.buffer(), format!("{KA}{OKAR}"));
    }

    #[test]
    fn a_kar_with_no_consonant_in_front_becomes_the_independent_vowel() {
        let mut engine = engine();
        let edit = press(&mut engine, KEY_D);
        assert_eq!(edit.erase, 0);
        assert_eq!(edit.insert, AA);
        assert_eq!(engine.buffer(), AA);
    }

    #[test]
    fn hasanta_and_a_kar_leave_the_consonant_and_add_the_vowel() {
        // Delphi behaviour, ported as-is: the hasanta is erased, the consonant
        // stays, and the vowel follows it.
        let mut engine = engine();
        press(&mut engine, KEY_A);
        press(&mut engine, KEY_S);

        let edit = press(&mut engine, KEY_D);
        assert_eq!(edit.erase, 1, "the hasanta goes");
        assert_eq!(edit.insert, AA);
        assert_eq!(engine.buffer(), format!("{KA}{AA}"));
    }

    #[test]
    fn a_reph_moves_in_front_of_the_consonant() {
        let mut engine = engine();
        press(&mut engine, KEY_A);

        let edit = press(&mut engine, KEY_H);
        assert_eq!(edit.erase, 1, "the consonant is re-typed behind the reph");
        assert_eq!(edit.insert, format!("{REPH}{KA}"));
        assert_eq!(engine.buffer(), format!("{REPH}{KA}"));
    }

    #[test]
    fn a_reph_stays_bare_when_it_has_nothing_to_move_past() {
        let mut engine = engine();
        let edit = press(&mut engine, KEY_H);
        assert_eq!(edit.erase, 0);
        assert_eq!(edit.insert, REPH);
    }

    #[test]
    fn a_chandrabindu_keeps_the_kar_in_front_of_it() {
        let mut engine = engine();
        press(&mut engine, KEY_A);
        press(&mut engine, KEY_J);

        let edit = press(&mut engine, KEY_D);
        assert_eq!(edit.erase, 1, "the chandrabindu is re-typed after the kar");
        assert_eq!(edit.insert, format!("{AAKAR}{CHANDRA}"));
        assert_eq!(engine.buffer(), format!("{KA}{AAKAR}{CHANDRA}"));
    }

    #[test]
    fn a_length_mark_after_a_consonant_becomes_an_ou_kar() {
        let mut engine = engine();
        press(&mut engine, KEY_A);
        let edit = press(&mut engine, KEY_L);
        assert_eq!(edit.erase, 0);
        assert_eq!(edit.insert, OUKAR);
        assert_eq!(engine.buffer(), format!("{KA}{OUKAR}"));
    }

    #[test]
    fn double_hasanta_becomes_a_zwnj() {
        let mut engine = engine();
        press(&mut engine, KEY_A);
        press(&mut engine, KEY_S);

        let edit = press(&mut engine, KEY_S);
        assert_eq!(edit.erase, 0);
        assert_eq!(edit.insert, ZWNJ.to_string());
    }

    #[test]
    fn space_commits_the_word_and_lets_the_host_type_it() {
        let mut engine = engine();
        press(&mut engine, KEY_A);

        let edit = press(&mut engine, VK_SPACE);
        assert_eq!(edit, Edit::noop());
        assert_eq!(engine.buffer(), "", "the word is committed");
        assert_eq!(engine.committed(), format!("{KA} "));
    }

    #[test]
    fn backspace_erases_one_character() {
        let mut engine = engine();
        press(&mut engine, KEY_A);
        press(&mut engine, KEY_A);

        let edit = press(&mut engine, VK_BACK);
        assert_eq!(edit.erase, 1);
        assert_eq!(edit.insert, "");
        assert_eq!(engine.buffer(), KA);
    }

    #[test]
    fn backspace_on_a_single_character_erases_the_word() {
        let mut engine = engine();
        press(&mut engine, KEY_A);

        let edit = press(&mut engine, VK_BACK);
        assert_eq!(edit.erase, 1);
        assert_eq!(engine.buffer(), "");
    }

    #[test]
    fn backspace_on_an_empty_buffer_is_left_to_the_host() {
        let mut engine = engine();
        assert_eq!(press(&mut engine, VK_BACK), Edit::noop());
    }

    #[test]
    fn an_unmapped_key_commits_the_word_and_is_left_to_the_host() {
        let mut engine = engine();
        press(&mut engine, KEY_A);

        let edit = engine.key(KeyEvent::key(0x70, Phase::Down));
        assert_eq!(edit, Edit::noop());
        assert_eq!(engine.buffer(), "");
        assert_eq!(engine.committed(), KA);
    }

    #[test]
    fn a_test_event_changes_nothing() {
        let mut engine = engine();
        press(&mut engine, KEY_A);

        let before = engine.buffer().to_owned();
        let edit = engine.key(KeyEvent::key(KEY_A, Phase::Test));
        assert_eq!(edit, Edit::noop());
        assert_eq!(engine.buffer(), before);
    }

    #[test]
    fn control_and_alt_shortcuts_reach_the_host_untouched() {
        let mut engine = engine();
        let mut event = KeyEvent::key(KEY_A, Phase::Down);
        event.modifiers.ctrl = true;
        assert_eq!(engine.key(event), Edit::noop());
        assert_eq!(engine.buffer(), "");
    }

    #[test]
    fn the_numpad_produces_bengali_digits() {
        let mut engine = engine();
        let edit = press(&mut engine, KEY_NUM_0);
        assert_eq!(edit.insert, "০");
    }

    #[test]
    fn ansi_mode_stays_idle_until_the_converter_is_ported() {
        let mut engine = engine();
        engine.set_mode(OutputMode::Ansi);

        let edit = press(&mut engine, KEY_A);
        assert_eq!(edit, Edit::noop());
        assert_eq!(engine.buffer(), "", "no half-converted text on screen");
    }

    #[test]
    fn settings_travel_with_the_key_state() {
        let mut engine = engine();
        engine.set_settings(TypingSettings {
            numpad_bangla: false,
            ..TypingSettings::default()
        });
        assert_eq!(press(&mut engine, KEY_NUM_0), Edit::noop());
    }
}
