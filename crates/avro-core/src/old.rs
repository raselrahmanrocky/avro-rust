//! The old-style typed-layout engine: `clsGenericLayoutOld`.
//!
//! Old style exists for one reason: `ি`, `ে` and `ৈ` are written *before* the
//! consonant they belong to, but stored *after* it. The engine therefore holds
//! a pre-base kar in memory — a kar run — until a consonant arrives and takes
//! it, and only then does the text appear. Everything else in the file hangs off
//! that record: a second identical kar commits it, a different kar replaces it,
//! a hasanta freezes it into a conjunct, a delimiter flushes it as a standalone
//! character, and backspace pops one press at a time.
//!
//! Unicode only, for the same reason as the modern engine (`docs/DECISIONS.md`
//! R-D13): the ANSI half of this file is a visual glyph stream driven by
//! `UnicodeToBijoy2000`, and modelling it here would mean porting that
//! converter first. The ANSI-only bookkeeping that has no meaning without it —
//! `AnsiMirror`, `KarAnchor`, `AnsiSplice`, `SpacePendingCount`, the isolated
//! modifier toggles — is not ported.
//!
//! Three things the Pascal does that look removable and are not:
//!
//! 1. **A kar press emits nothing.** The document shows nothing until the
//!    consonant arrives; that is what makes `ি` then `ক` produce `কি` with no
//!    dummy character to clean up.
//! 2. **Backspace on a pending kar cancels it and stops there.** The screen does
//!    not change, but the host must not delete a character either — the press is
//!    consumed ([`Edit::swallow`]).
//! 3. **A kar is *spent* on one consonant.** After `ি` + `ক`, the next consonant
//!    must not pull the same kar again: `জ্বি` + `ত` is `জ্বিত`, not `জ্বতি`.
//!
//! The Delphi oracle now covers most of these: space flush (c000208), word-start
//! backspace (c000212), reph-tail backspace (c000210), double hasanta ZWNJ
//! (c000207), chandrabindu reorder (c000205), the e-kar→e-kar commit
//! (c000211), the hasanta→vowel precedence (c000202, c000212). The ANSI
//! converter and post-base kars still have no oracle evidence.

use avro_layout::{Layout, LayoutError, LayoutId};

use crate::chars::{
    B_A, B_AA, B_AAKAR, B_CHANDRA, B_EKAR, B_HASANTA, B_IIKAR, B_IKAR, B_LENGTH_MARK, B_O, B_OIKAR,
    B_OKAR, B_OU, B_OUKAR, B_R, B_Z, ZWJ, ZWNJ, is_kar, is_pure_consonant,
};
use crate::typing::{
    REPH, TypingSettings, VK_BACK, VK_RETURN, VK_SPACE, VK_TAB, Word, Z_PHALA, diff, hasanta_vowel,
    insert_kar, is_caret_moving_key, is_ignorable_modifier_key, single_char,
};
use crate::{Edit, Engine, KeyEvent, OutputMode, Phase};

/// What the engine decided to do with one keystroke.
#[derive(Debug)]
enum Emit {
    /// Type this text and swallow the key.
    Type(String),
    /// Type this text, then let the host type the key as well (a buffered kar
    /// flushed in front of the host's delimiter).
    TypePass(String),
    /// Change nothing, consume the key.
    Consume,
    /// Change nothing, let the host type the key.
    Pass,
}

/// The buffer, the kar run and the settings: everything that changes while
/// typing.
#[derive(Debug, Clone, Default)]
struct Core {
    settings: TypingSettings,
    mode: OutputMode,
    word: Word,
    /// What was on screen before the current keystroke (`PrevBanglaT`).
    previous: String,
    /// The kar presses of the live run, oldest first (`KarPressUni`).
    presses: Vec<char>,
    /// The pre-base kar waiting for a consonant (`EKarActive` and friends).
    armed: Option<char>,
    /// Whether this run may still take a consonant (`KarCanBind`).
    can_bind: bool,
    /// The committed ledger (`CommittedBanglaT`).
    committed: String,
    /// Host characters behind the caret that are not in the ledger.
    pending_host_chars: usize,
}

impl Core {
    /// A kar press is live: it is armed and the run is not empty.
    fn kar_active(&self) -> bool {
        self.armed.is_some() && !self.presses.is_empty()
    }

    /// Forgets the run, and with it every glyph it still owed the screen
    /// (`ClearKarRun`).
    fn clear_run(&mut self) {
        self.presses.clear();
        self.armed = None;
        self.can_bind = false;
    }

    /// The whole run in typed order (`KarUniRun`); `without_last` drops the press
    /// a consonant is about to take.
    fn kar_run(&self, without_last: bool) -> String {
        let keep = self.presses.len().saturating_sub(usize::from(without_last));
        self.presses.iter().take(keep).copied().collect()
    }

    /// Forgets the word while the screen keeps its text (`ResetLastChar`).
    fn forget(&mut self) {
        self.word.reset();
        self.previous.clear();
    }

    /// `PressPreBaseKar`: a pre-base kar key.
    ///
    /// In Unicode the kar is never emitted on the first press — it is only
    /// armed. Pressing the same kar again commits it, `ী` commits whatever run is
    /// pending, and a different kar replaces it (nothing was visible, so nothing
    /// is lost).
    fn press_pre_base_kar(&mut self, kar: char) -> Emit {
        if kar == B_IIKAR {
            let mut out = if self.kar_active() {
                self.kar_run(false)
            } else {
                String::new()
            };
            self.clear_run();
            out.push(B_IIKAR);
            return Emit::Type(out);
        }

        if self.armed == Some(kar) {
            self.clear_run();
            return Emit::Type(String::from(kar));
        }

        self.clear_run();
        self.presses.push(kar);
        self.armed = Some(kar);
        self.can_bind = true;
        Emit::Consume
    }

    /// `ResolveHasantaVowelPrefix`: a kar key arrived while a hasanta is pending.
    ///
    /// Returns what has to be typed in front of the vowel letter — always empty
    /// in Unicode, because the run it would re-materialise was never emitted; the
    /// work is in what it deletes.
    fn resolve_hasanta_prefix(&mut self) -> String {
        let chars: Vec<char> = self.word.shown.chars().collect();
        let presses = self.presses.len();

        if self.kar_active() && !chars.is_empty() {
            let run: String = self.presses.iter().copied().collect();
            let mut want = run;
            want.push(B_HASANTA);

            if chars.len() > presses {
                let tail: String = chars[chars.len() - presses - 1..].iter().collect();
                if tail == want {
                    // Attached to a consonant: keep the kar, drop the hasanta.
                    let attached = chars.len() >= presses + 2
                        && is_pure_consonant(chars[chars.len() - presses - 2]);
                    if attached {
                        self.word.backspace(1);
                    } else {
                        // Bare at a word start: the whole run and the hasanta go.
                        self.word.backspace(presses + 1);
                    }
                    self.clear_run();
                    return String::new();
                }
            }

            if chars.last() == Some(&B_HASANTA) {
                // Pending in memory behind the hasanta: drop the hasanta only.
                self.word.backspace(1);
                self.clear_run();
                return String::new();
            }
        }

        self.word.backspace(1);
        String::new()
    }

    /// `InsertReph`. Old style has no `OldStyleReph` switch: the reph always
    /// moves when it has something to move past.
    fn insert_reph(&mut self) -> String {
        let mut bare = String::from(B_R);
        bare.push(B_HASANTA);

        let mut movable = false;
        if is_pure_consonant(self.word.last_char()) {
            movable = true;
        } else if is_kar(self.word.last_char()) {
            movable = is_pure_consonant(self.word.nth(2));
        } else if self.word.last_char() == B_CHANDRA {
            movable = is_pure_consonant(self.word.nth(2))
                || (is_kar(self.word.nth(2)) && is_pure_consonant(self.word.nth(3)));
        }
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
            if i >= crate::typing::TRACK_LEN {
                break;
            }
        }

        bare
    }

    /// The single diff for this keystroke (`ParseAndSendNow`).
    fn finish(&mut self) -> Edit {
        let new = std::mem::take(&mut self.word.shown);
        let edit = diff(&self.previous, &new);
        self.previous = new.clone();
        self.word.shown = new;
        edit
    }

    fn emit(&mut self, text: &str, pass: bool, forget: bool) -> Edit {
        if !text.is_empty() {
            self.word.push(text);
            self.word.shown.push_str(text);
        }
        let edit = self.finish();
        if forget {
            self.forget();
        }
        if pass { edit.passing() } else { edit }
    }

    /// `DoBackspace`, Unicode mode.
    fn backspace(&mut self) -> Edit {
        // A kar that exists only in memory: one press cancels it and nothing
        // else. The host must not see this backspace.
        if self.armed.is_some() && !self.word.shown.ends_with(B_HASANTA) {
            self.clear_run();
            return Edit::swallow();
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
                delete = 2;
            }
        }

        if len <= delete {
            if self.word.is_empty() && self.pending_host_chars > 0 {
                self.pending_host_chars -= 1;
                if self.committed.ends_with(' ') {
                    self.committed.pop();
                }
                self.forget();
                return Edit::noop();
            }

            let erase: u32 = self
                .word
                .shown
                .chars()
                .map(|ch| ch.len_utf16() as u32)
                .sum();
            self.forget();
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
            if self.presses.is_empty() {
                self.clear_run();
            }
            return self.finish();
        }

        self.word.backspace(delete);
        if self.presses.is_empty() {
            self.clear_run();
        }
        self.finish()
    }

    /// `MyProcessVKeyDown`, Unicode mode. Returns the step and whether the word
    /// is forgotten afterwards (a delimiter, or an unmapped key).
    fn dispatch(&mut self, vk: u32, key: Option<&str>) -> (Emit, bool) {
        let single = single_char(key);
        let text = key.unwrap_or("");

        // A hasanta is pending: a kar key here means the independent vowel, not a
        // floating kar — except for the reph pattern (`ক` `র্` `ে` `ম`).
        if self.word.last_char() == B_HASANTA {
            let key_is_kar =
                matches!(single, Some(k) if k == B_EKAR || k == B_IKAR || k == B_OIKAR);
            let reph_context = self.word.nth(2) == B_R
                && self.word.nth(3) != B_HASANTA
                && self.word.nth(3) != ' '
                && single != Some(B_IKAR);

            if !reph_context || self.can_bind || !key_is_kar {
                // A chandrabindu in front of the hasanta: the vowel sign goes
                // between the consonant and the chandrabindu.
                if self.word.nth(2) == B_CHANDRA
                    && matches!(single, Some(k) if k == B_O
                        || k == B_OU
                        || k == B_OKAR
                        || k == B_OUKAR
                        || k == B_LENGTH_MARK)
                {
                    self.word.backspace(2);
                    self.clear_run();
                    let kar = if single == Some(B_O) || single == Some(B_OKAR) {
                        B_OKAR
                    } else {
                        B_OUKAR
                    };
                    return (Emit::Type(format!("{kar}{B_CHANDRA}")), false);
                }

                if let Some(k) = single {
                    if let Some(vowel) = hasanta_vowel(k) {
                        let prefix = self.resolve_hasanta_prefix();
                        return (Emit::Type(format!("{prefix}{vowel}")), false);
                    }
                    if k == B_O || k == B_OUKAR {
                        let prefix = self.resolve_hasanta_prefix();
                        let kar = if k == B_O { B_OKAR } else { B_OU };
                        return (Emit::Type(format!("{prefix}{kar}")), false);
                    }
                    if k == B_OU || k == B_LENGTH_MARK {
                        let prefix = self.resolve_hasanta_prefix();
                        return (Emit::Type(format!("{prefix}{B_OUKAR}")), false);
                    }
                    if k == B_HASANTA {
                        if self.armed.is_some() {
                            // A kar hides behind this hasanta: swallow the
                            // second hasanta so the conjunct stays intact.
                            return (Emit::Consume, false);
                        }
                        return (Emit::Type(String::from(ZWNJ)), false);
                    }
                }
            }
        }

        // Pre-base kars: `ে`, `ি`, `ৈ` arm; `ী` is post-base and commits.
        if let Some(k) = single {
            if k == B_EKAR || k == B_IKAR || k == B_IIKAR || k == B_OIKAR {
                return (self.press_pre_base_kar(k), false);
            }
        }

        // A visible attached e-kar (consonant-first typing) becomes O/OU.
        if single == Some(B_AAKAR) && self.word.last_char() == B_EKAR {
            self.clear_run();
            self.word.backspace(1);
            return (
                Emit::Type(insert_kar(
                    &mut self.word,
                    self.settings.fix_chandra,
                    B_OKAR,
                )),
                false,
            );
        }
        if single == Some(B_LENGTH_MARK) {
            if self.word.last_char() == B_EKAR {
                self.clear_run();
                self.word.backspace(1);
                return (
                    Emit::Type(insert_kar(
                        &mut self.word,
                        self.settings.fix_chandra,
                        B_OUKAR,
                    )),
                    false,
                );
            }
            if self.word.last_char() == B_CHANDRA {
                // Reorder only: the raw length mark goes in front of the
                // chandrabindu, it does not compose into `ৌ`.
                self.clear_run();
                self.word.backspace(1);
                return (Emit::Type(format!("{B_LENGTH_MARK}{B_CHANDRA}")), false);
            }
        }

        // Hasanta: after a visible kar it keeps the kar on screen and arms it for
        // the coming conjunct.
        if single == Some(B_HASANTA) {
            let last = self.word.last_char();
            if last == B_EKAR || last == B_IKAR || last == B_OIKAR {
                if self.presses.is_empty() {
                    self.presses.push(last);
                }
                self.armed = Some(last);
                self.can_bind = true;
                return (Emit::Type(String::from(B_HASANTA)), false);
            }
            if last == ZWNJ {
                return (Emit::Consume, false);
            }
            return (Emit::Type(String::from(B_HASANTA)), false);
        }

        match vk {
            VK_RETURN | VK_TAB => {
                let had = self.kar_active();
                let run = self.kar_run(false);
                self.clear_run();
                if had {
                    (Emit::TypePass(run), true)
                } else {
                    (Emit::Pass, true)
                }
            }
            VK_SPACE => {
                // The pending run becomes text before the delimiter; the space
                // itself is the host's to type. Captured from the Delphi engine
                // (corpus c000208): `j, space` emits the `ক` and nothing for the
                // space, and a space with no pending kar emits nothing at all.
                // Typing the space here would spend the key twice, once in the
                // edit and once in the host.
                let run = if self.kar_active() {
                    self.kar_run(false)
                } else {
                    String::new()
                };
                self.clear_run();
                if run.is_empty() {
                    (Emit::Pass, true)
                } else {
                    (Emit::TypePass(run), true)
                }
            }
            _ => self.dispatch_text(key, single, text),
        }
    }

    fn dispatch_text(
        &mut self,
        key: Option<&str>,
        single: Option<char>,
        text: &str,
    ) -> (Emit, bool) {
        if let Some(armed) = self.armed {
            // A kar typed first sits before a pending hasanta: the consonant
            // completes the conjunct and the kar re-forms after it.
            let run = self.kar_run(false);
            let mut want = run;
            want.push(B_HASANTA);
            if self.kar_active()
                && self.word.len() > self.presses.len()
                && self.word.shown.ends_with(&want)
            {
                if let Some(k) = single.filter(|ch| is_pure_consonant(*ch)) {
                    let last_kar = *self.presses.last().expect("the run is not empty");
                    self.word.backspace(2);
                    if self.word.shown.ends_with(B_HASANTA) {
                        self.word.backspace(1);
                    }
                    self.clear_run();
                    return (Emit::Type(format!("{B_HASANTA}{k}{last_kar}")), false);
                }
            }

            // An earlier committed kar sits at the end of the buffer.
            let in_buffer = self.can_bind && self.word.shown.ends_with(armed);

            if armed == B_EKAR && single == Some(B_AAKAR) {
                self.clear_run();
                if self.word.shown.ends_with(B_HASANTA) {
                    self.word.backspace(1);
                }
                return (Emit::Type(String::from(B_OKAR)), false);
            }
            if armed == B_EKAR && single == Some(B_LENGTH_MARK) {
                self.clear_run();
                if self.word.shown.ends_with(B_HASANTA) {
                    self.word.backspace(1);
                }
                return (Emit::Type(String::from(B_OUKAR)), false);
            }

            if let Some(k) = single.filter(|ch| is_pure_consonant(*ch)) {
                let produced = if self.word.shown.ends_with(B_HASANTA) {
                    // The hasanta joins the new conjunct: `ে` + `্` + `ম` →
                    // `্মে`.
                    self.word.backspace(1);
                    format!("{}{B_HASANTA}{k}{armed}", self.kar_run(true))
                } else if in_buffer {
                    // The tail is an earlier committed kar, attached to its own
                    // letter: `ক` + `ি` + `ি` + `ত` → `কিতি`.
                    format!("{k}{armed}")
                } else {
                    format!("{}{k}{armed}", self.kar_run(true))
                };
                self.clear_run();
                return (Emit::Type(produced), false);
            }

            if text == REPH {
                let run = self.kar_run(false);
                self.clear_run();
                let reph = self.insert_reph();
                return (Emit::Type(format!("{run}{reph}")), false);
            }

            if key.is_none() {
                // The word ends here: the run becomes standalone text and the
                // host types its own character.
                let run = self.kar_run(false);
                self.clear_run();
                return (Emit::TypePass(run), true);
            }

            // Any other key ends the run without erasing it.
            let run = self.kar_run(false);
            self.clear_run();
            return (Emit::Type(format!("{run}{text}")), false);
        }

        if text == REPH {
            return (Emit::Type(self.insert_reph()), false);
        }

        if single == Some(B_AAKAR) {
            if self.word.last_char() == B_A {
                self.word.backspace(1);
                return (Emit::Type(String::from(B_AA)), false);
            }
            return (
                Emit::Type(insert_kar(
                    &mut self.word,
                    self.settings.fix_chandra,
                    B_AAKAR,
                )),
                false,
            );
        }

        if text == Z_PHALA {
            let last = self.word.last_char();
            if last == B_R && self.word.nth(2) != B_HASANTA {
                return (Emit::Type(format!("{ZWJ}{B_HASANTA}{B_Z}")), false);
            }
            if is_kar(last) {
                if self.word.nth(2) == B_R && self.word.nth(3) != B_HASANTA {
                    self.word.backspace(1);
                    return (Emit::Type(format!("{ZWJ}{text}{last}")), false);
                }
                self.word.backspace(1);
                return (Emit::Type(format!("{text}{last}")), false);
            }
            return (Emit::Type(text.to_owned()), false);
        }

        if key.is_none() {
            return (Emit::Pass, true);
        }

        if let Some(k) = single {
            // A phala after a kar: the kar stays in front of it.
            if text.chars().count() > 1
                && text.starts_with(B_HASANTA)
                && is_kar(self.word.last_char())
            {
                let last = self.word.last_char();
                self.word.backspace(1);
                return (Emit::Type(format!("{text}{last}")), false);
            }
            if is_kar(k) {
                return (
                    Emit::Type(insert_kar(&mut self.word, self.settings.fix_chandra, k)),
                    false,
                );
            }
        }

        (Emit::Type(text.to_owned()), false)
    }

    /// `MyProcessVKeyDown`, Unicode mode.
    fn down(&mut self, layout: &Layout, event: KeyEvent) -> Edit {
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
            return self.backspace();
        }

        let key = Layout::character_for(layout, event.vk, self.settings.key_state(&event));
        let key = key.filter(|value| !value.is_empty());
        let (emit, forget) = self.dispatch(event.vk, key);

        match emit {
            Emit::Type(text) => self.emit(&text, false, forget),
            Emit::TypePass(text) => self.emit(&text, true, forget),
            Emit::Consume => Edit::swallow(),
            Emit::Pass => {
                if forget {
                    self.forget();
                }
                self.previous = self.word.shown.clone();
                Edit::noop()
            }
        }
    }
}

/// An old-style engine.
#[derive(Debug, Clone)]
pub struct OldEngine {
    layout: Layout,
    core: Core,
}

impl OldEngine {
    /// An engine on `layout` with the default settings and Unicode output.
    #[must_use]
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            core: Core::default(),
        }
    }

    /// What the engine believes is on screen for the current word.
    #[must_use]
    pub fn buffer(&self) -> &str {
        &self.core.word.shown
    }

    /// The pre-base kar waiting for a consonant, if any.
    #[must_use]
    pub fn pending_kar(&self) -> Option<char> {
        self.core.armed
    }

    /// The committed ledger, for tests and crash reports.
    #[must_use]
    pub fn committed(&self) -> &str {
        &self.core.committed
    }

    /// The current settings.
    #[must_use]
    pub fn settings(&self) -> TypingSettings {
        self.core.settings
    }

    /// Replaces the settings.
    pub fn set_settings(&mut self, settings: TypingSettings) {
        self.core.settings = settings;
    }
}

impl Engine for OldEngine {
    fn key(&mut self, event: KeyEvent) -> Edit {
        if self.core.mode != OutputMode::Unicode {
            return Edit::noop();
        }
        match event.phase {
            Phase::Down => self.core.down(&self.layout, event),
            Phase::Up | Phase::Test => Edit::noop(),
        }
    }

    fn reset(&mut self) {
        self.core.forget();
        self.core.clear_run();
        self.core.committed.clear();
        self.core.pending_host_chars = 0;
    }

    fn set_layout(&mut self, layout: LayoutId) -> Result<(), LayoutError> {
        if layout == self.layout.id {
            Ok(())
        } else {
            Err(LayoutError::UnknownLayout(layout.as_str().to_owned()))
        }
    }

    fn set_mode(&mut self, mode: OutputMode) {
        self.core.mode = mode;
    }
}
