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
//! Both output modes are ported. The buffer and every rule above stay in
//! Unicode; in ANSI the engine converts the previous and the new buffer with
//! [`avro_ansi::delphi::convert_engine`] and emits the difference between the
//! two visual strings, so a pre-base kar re-shapes the consonant in front of it.
//! The committed ledger behind the word is converted the same way when
//! backspace crosses a word boundary.
//!
//! What is **not** ported yet, on purpose:
//!
//! * Loading a layout from disk ([`avro_layout::load_json`] is still unported);
//!   the engine takes a built [`Layout`].

use avro_layout::{Layout, LayoutError, LayoutId};

use crate::chars::{
    B_AAKAR, B_CHANDRA, B_EKAR, B_HASANTA, B_IKAR, B_LENGTH_MARK, B_O, B_OIKAR, B_OKAR, B_OUKAR,
    B_R, B_Z, ZWJ, ZWNJ, is_kar, is_pure_consonant,
};
use crate::typing::{
    AnsiMapping, REPH, TypingSettings, VK_BACK, VK_RETURN, VK_SPACE, VK_TAB, Word, Z_PHALA, diff,
    hasanta_vowel, independent_vowel, is_caret_moving_key, is_ignorable_modifier_key, single_char,
};
use crate::{Edit, Engine, KeyEvent, OutputMode, Phase};

/// The size of the look-back window; see [`crate::typing`].
pub use crate::typing::TRACK_LEN;

/// Whether `ch` is a pre-base kar the ANSI typing exception holds for the next
/// consonant: `ি`, `ে` and `ৈ`.
fn is_ansi_pre_base_kar(ch: char) -> bool {
    matches!(ch, B_IKAR | B_EKAR | B_OIKAR)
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
    /// The ANSI mapping the session types with (R-D21).
    mapping: AnsiMapping,
    /// Stateful converter for the live word (toggle state).
    converter: avro_ansi::delphi::Converter,
    word: Word,
    /// What was on screen before the current keystroke (`PrevBanglaT`).
    previous: String,
    /// The committed ledger (`CommittedBanglaT`): text already put behind a
    /// delimiter, newest last, capped at 24 characters.
    committed: String,
    /// Host characters behind the caret that are not in the ledger
    /// (`PendingHostChars`).
    pending_host_chars: usize,
    /// ANSI only: the pre-base kar (ি/ে/ৈ) typed after existing text, held at
    /// the caret for the next consonant.
    pending_pre_kar: Option<char>,
    /// ANSI only: the glyphs actually on screen for the live word.
    ansi_screen: String,
}

impl Core {
    /// `InsertKar`: places a kar, fixing the chandrabindu order first.
    ///
    /// With `AutomaticallyFixChandra` on, a chandrabindu already in the buffer
    /// stays *after* the kar (`কঁ` + `ো` → `কোঁ`), the O/OU ligature replaces an
    /// e-kar instead of stacking on it, and a second kar does not stack at all.
    fn insert_kar(&mut self, kar: char) -> String {
        crate::typing::insert_kar(&mut self.word, self.settings.fix_chandra, kar)
    }

    /// ANSI only: a pre-base kar lands at the caret and waits for a consonant.
    fn hold_pre_base_kar(&mut self, kar: char) -> String {
        if self.pending_pre_kar.replace(kar).is_some() {
            // A second pre-base kar replaces the held one.
            self.word.backspace(1);
        }
        String::from(kar)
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
        self.pending_pre_kar = None;
        self.ansi_screen.clear();
        self.converter.reset();
    }

    /// Forgets everything this session typed; see [`Engine::reset`].
    fn reset_session(&mut self) {
        self.reset_word();
        self.previous.clear();
        self.committed.clear();
        self.pending_host_chars = 0;
    }

    /// Installs an ANSI mapping (R-D21).
    ///
    /// A version switch is not a keystroke: `finish` converts `previous` as the
    /// text on screen, so keeping a word typed under the old table would diff
    /// against glyphs the new one never put there.
    fn install_mapping(&mut self, mapping: AnsiMapping) {
        self.converter = avro_ansi::delphi::Converter::new(mapping.mapping().clone());
        self.mapping = mapping;
        self.reset_session();
    }

    /// Emits the single diff for this keystroke: erase the mismatched tail of
    /// what was on screen, type what replaced it (`ParseAndSendNow`).
    fn finish(&mut self) -> Edit {
        let new = std::mem::take(&mut self.word.shown);
        let edit = if self.mode == OutputMode::Ansi {
            // The screen is the ANSI glyphs; a held pre-base kar renders at the
            // caret, so the diff base is the last rendered screen, not a fresh
            // conversion of the logical buffer.
            let after = self.ansi_render(&new);
            let edit = diff(&self.ansi_screen, &after);
            self.ansi_screen = after;
            edit
        } else {
            diff(&self.previous, &new)
        };
        self.previous = new.clone();
        self.word.shown = new;
        edit
    }

    /// The ANSI glyphs `word` puts on screen right now.
    ///
    /// A held pre-base kar sits at the caret — after the converted text that
    /// precedes it — instead of being reordered backwards over the consonant
    /// typed before it, which is the one ANSI typing exception.
    fn ansi_render(&mut self, word: &str) -> String {
        if let Some(kar) = self.pending_pre_kar
            && word.ends_with(kar)
        {
            let keep = word.len() - kar.len_utf8();
            format!(
                "{}{}",
                self.mapping.convert(&word[..keep]),
                self.mapping.convert(&kar.to_string())
            )
        } else {
            self.converter.convert(word)
        }
    }

    /// `DoBackspace`.
    fn do_backspace(&mut self) -> Edit {
        // ANSI: a held pre-base kar is deleted as the character at the caret,
        // so the exception state ends with it.
        if self.mode == OutputMode::Ansi {
            self.pending_pre_kar = None;
        }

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

            // In ANSI the committed ledger describes glyphs still on screen
            // behind the caret, and one Bangla letter is often several ANSI
            // characters. Delphi's ANSI branch erases exactly one unit with
            // its own width and re-shapes what survives (DoBackspace branch 2).
            if self.mode == OutputMode::Ansi && self.word.is_empty() && !self.committed.is_empty() {
                let chars: Vec<char> = self.committed.chars().collect();
                let count = chars.len();
                let new_committed: String = if count >= 3
                    && chars[count - 3] == B_R
                    && chars[count - 2] == B_HASANTA
                    && is_pure_consonant(chars[count - 1])
                {
                    let mut out: String = chars[..count - 3].iter().collect();
                    out.push(chars[count - 1]);
                    out
                } else if count >= 4
                    && (chars[count - 3] == ZWJ || chars[count - 3] == ZWNJ)
                    && chars[count - 2] == B_HASANTA
                    && chars[count - 1] == B_Z
                {
                    chars[..count - 3].iter().collect()
                } else if count >= 3
                    && chars[count - 2] == B_HASANTA
                    && (chars[count - 1] == B_Z || chars[count - 1] == B_R)
                    && chars[count - 3] != B_R
                {
                    chars[..count - 2].iter().collect()
                } else {
                    chars[..count - 1].iter().collect()
                };
                let before = self.mapping.convert(&self.committed);
                let after = self.mapping.convert(&new_committed);
                self.committed = new_committed;
                self.reset_word();
                self.previous.clear();
                self.ansi_screen.clear();
                return diff(&before, &after);
            }

            // A word behind the caret with no Bengali text to delete (only a
            // hasanta / joiner / reph run that was never put on the screen):
            // the press cancels the pending run and the host deletes the saved
            // consonant behind it. Captured from the Delphi engine (corpus
            // c000503, c000510, c000511, c000512, c000513, c000514, c000516):
            // `j, g, j, backspace` → `ক্` then nothing, `j, g, x, backspace` →
            // `ও` then nothing, `j, d, backspace` → `ই` then nothing.
            //
            // The pending run is always empty here: the only backspace a pending
            // hasanta can meet before a consonant is the reph-tail case, which
            // deletes the consonant itself and is handled above.
            let pending = self
                .word
                .shown
                .chars()
                .filter(|c| matches!(*c, B_HASANTA | ZWJ | ZWNJ))
                .count();
            if pending == len && !self.word.is_empty() && self.pending_host_chars == 0 {
                if self.mode == OutputMode::Ansi {
                    let before = self.mapping.convert(&self.previous);
                    let after = String::new();
                    let edit = diff(&before, &after);
                    self.reset_word();
                    self.previous.clear();
                    self.ansi_screen.clear();
                    return edit;
                }
                self.reset_word();
                return Edit::swallow();
            }

            // Nothing of ours behind the caret but the word just typed: the
            // engine forgets the word and lets the host's own backspace remove
            // the character. Captured from the Delphi engine: `j, backspace`
            // emits nothing, while `j, j, backspace` erases one (corpus
            // c000312, and `d`/`j` give the same answer). Erasing here would
            // spend the key twice once the host deletes as well.
            self.reset_word();
            self.previous.clear();
            self.ansi_screen.clear();
            return Edit::noop();
        }

        if reph_tail {
            let saved = chars[len - 1];
            if self.mode == OutputMode::Ansi {
                // DoBackspace sends the converted three-character tail as
                // the erase width and the converted consonant as the insert;
                // the surviving text is not re-diffed.
                let tail: String = chars[len - 3..].iter().collect();
                let erase = self.mapping.convert(&tail).encode_utf16().count() as u32;
                let insert = self.mapping.convert(&String::from(saved));
                self.word.backspace(3);
                self.word.shown.push(saved);
                self.word.push(&String::from(saved));
                self.previous = self.word.shown.clone();
                self.ansi_screen = self.converter.convert(&self.word.shown);
                return Edit::replace(erase, insert);
            }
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

        // ANSI mode, one typing exception: a pre-base kar (ি/ে/ৈ) typed after
        // existing text stays at the caret as a pending kar for the next
        // consonant. It never pulls backwards over the consonant typed before
        // it, and the next consonant binds it forward. A kar after a hasanta
        // is not this exception: `্` + kar keeps forming the independent vowel
        // (`্` + `া` → `আ`), exactly as in Unicode mode.
        if self.mode == OutputMode::Ansi {
            if let Some(ch) = single
                && is_ansi_pre_base_kar(ch)
                && self.word.last_char() != B_HASANTA
            {
                return Some(self.hold_pre_base_kar(ch));
            }
            if self.pending_pre_kar.is_some() {
                let is_plain_consonant =
                    single.is_some_and(is_pure_consonant) && text.chars().count() == 1;
                if is_plain_consonant {
                    let kar = self.pending_pre_kar.take().unwrap();
                    self.word.backspace(1);
                    return Some(format!("{text}{kar}"));
                }
                // A non-consonant key commits the held kar in place.
                self.pending_pre_kar = None;
            }
        }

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

    /// The ANSI mapping this engine types with (R-D21).
    #[must_use]
    pub fn ansi_mapping(&self) -> &AnsiMapping {
        &self.core.mapping
    }

    /// Switches the ANSI mapping: the built-in table, or one of the shipped
    /// `Ansi V1` … `Ansi V7` files. The word being typed is abandoned, because
    /// its glyphs were made by the table being replaced.
    pub fn set_ansi_mapping(&mut self, mapping: AnsiMapping) {
        self.core.install_mapping(mapping);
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

impl Engine for ModernEngine {
    fn key(&mut self, event: KeyEvent) -> Edit {
        match event.phase {
            Phase::Down => self.core.down(&self.layout, event),
            Phase::Up | Phase::Test => Edit::noop(),
        }
    }

    fn reset(&mut self) {
        self.core.reset_session();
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

    fn set_ansi_mapping(&mut self, mapping: AnsiMapping) {
        self.core.install_mapping(mapping);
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
    fn backspace_on_a_single_character_is_left_to_the_host() {
        let mut engine = engine();
        press(&mut engine, KEY_A);

        // The engine forgets the word; the host deletes the character itself.
        // Captured from the Delphi engine (`j, backspace` emits nothing).
        let edit = press(&mut engine, VK_BACK);
        assert_eq!(edit, Edit::noop());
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
    fn ansi_mode_emits_the_converted_diff() {
        let mut engine = engine();
        engine.set_mode(OutputMode::Ansi);

        let first = press(&mut engine, KEY_A);
        assert_eq!((first.erase, first.insert.as_str()), (0, "K"));

        let second = press(&mut engine, KEY_S);
        assert_eq!((second.erase, second.insert.as_str()), (0, "&"));
        assert_eq!(engine.buffer(), format!("{KA}{HASANTA}"));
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
