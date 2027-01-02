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
//! Both output modes are ported, but they cannot share one buffer. In ANSI the
//! pre-base kar is ink as soon as it is pressed, so `Core` keeps `ansi_mirror`
//! (`AnsiMirror`) as the screen truth: the Unicode word still stores the kar
//! after its consonant, and the mirror stores the glyph in the order it was
//! typed. A batch appends only the new key's glyph when the pending run is
//! already ink. Backspace pops the pending glyph or diffs the mirror against the
//! new word.
//! The isolated-modifier toggles (`LastIsoToggleKey`) and the `AnsiSplice`
//! reseating rules are not ported; the block-11 captures do not exercise them.
//!
//! Three things the Pascal does that look removable and are not:
//!
//! 1. **In Unicode, a kar press emits nothing.** The document shows nothing
//!    until the consonant arrives; that is what makes `ি` then `ক` produce `কি`
//!    with no dummy character to clean up. ANSI cannot wait: the kar is already
//!    ink, so the press emits its glyph.
//! 2. **Backspace on a pending kar stops there.** In Unicode the screen does not
//!    change, but the host must not delete a character either — the press is
//!    consumed ([`Edit::swallow`]). In ANSI it erases the kar's glyph and keeps
//!    the consonant.
//! 3. **A kar is *spent* on one consonant.** After `ি` + `ক`, the next consonant
//!    must not pull the same kar again: `জ্বি` + `ত` is `জ্বিত`, not `জ্বতি`.
//!
//! The Delphi oracle now covers most of these: space flush (c000208), word-start
//! backspace (c000212), reph-tail backspace (c000210), double hasanta ZWNJ
//! (c000207), chandrabindu reorder (c000205), the e-kar→e-kar commit
//! (c000211), and the hasanta→vowel precedence (c000202, c000212). The ANSI
//! streams are the block-11 captures (`c0030xx`).

use avro_layout::{Layout, LayoutError, LayoutId};

use crate::chars::{
    B_A, B_AA, B_AAKAR, B_CHANDRA, B_EKAR, B_HASANTA, B_IIKAR, B_IKAR, B_LENGTH_MARK, B_O, B_OIKAR,
    B_OKAR, B_OU, B_OUKAR, B_R, B_Z, ZWJ, ZWNJ, is_kar, is_pure_consonant,
};
use crate::typing::{
    AnsiMapping, REPH, TypingSettings, VK_BACK, VK_RETURN, VK_SPACE, VK_TAB, Word, Z_PHALA, diff,
    hasanta_vowel, insert_kar, is_caret_moving_key, is_ignorable_modifier_key, single_char,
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
    /// ANSI only: append a pre-base kar to the visual stream. The Unicode
    /// buffer is unchanged because the kar is still only armed.
    Stream(String),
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
    /// The ANSI mapping the session types with (R-D21).
    mapping: AnsiMapping,
    /// Stateful converter for the live word (toggle state).
    converter: avro_ansi::delphi::Converter,
    word: Word,
    /// What was on screen before the current keystroke (`PrevBanglaT`).
    previous: String,
    /// The ANSI visual stream for the live word (`AnsiMirror`): glyphs in the
    /// order they were put on screen, including a pre-base kar that is still
    /// only armed in the Unicode buffer.
    ansi_mirror: String,
    /// The kar presses of the live run, oldest first (`KarPressUni`).
    presses: Vec<char>,
    /// The glyph each press put on screen (`KarPressAns`), one per entry in
    /// `presses`: a backspace pops exactly one of them.
    press_glyphs: Vec<String>,
    /// Glyphs on screen that the Unicode buffer does not spell yet
    /// (`KarInkRun`): the frozen presses plus the press still waiting.
    ink: String,
    /// The buffer text the ink was typed behind (`KarAnchor`).
    ink_anchor: String,
    /// Its conversion — the seam `AnsiSplice` puts the ink back at
    /// (`KarAnchorConv`).
    ink_anchor_conv: String,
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

    /// Forgets the Unicode side of the run (`ClearKarRun`): the kars are taken
    /// out of the buffer's plan, while the ink they already put on screen
    /// stays until `clear_ink`.
    fn clear_run(&mut self) {
        self.presses.clear();
        self.armed = None;
        self.can_bind = false;
    }

    /// `ClearKarRun`: the ink is spelled by the buffer (or the word is over).
    fn clear_ink(&mut self) {
        self.press_glyphs.clear();
        self.ink.clear();
        self.ink_anchor.clear();
        self.ink_anchor_conv.clear();
    }

    /// `AnsiSplice`: put the ink back at the position it was typed in.
    ///
    /// The buffer's conversion is split at the anchor's conversion — the text
    /// the ink was typed behind — and the ink goes in between, so a consonant
    /// that binds the last press appends after the frozen glyphs instead of
    /// erasing them (`j,ে,ি,j` → `R‡wR`, capture c006905). If the anchor no
    /// longer lines up, the ink goes at the end.
    fn ansi_splice(&self, conv: &str) -> String {
        if self.ink.is_empty() {
            return conv.to_owned();
        }
        let seam = self.ink_anchor_conv.chars().count();
        let head: String = conv.chars().take(seam).collect();
        if seam == 0 || head == self.ink_anchor_conv {
            let rest: String = conv.chars().skip(seam).collect();
            format!("{head}{}{rest}", self.ink)
        } else {
            format!("{conv}{}", self.ink)
        }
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
        self.clear_ink();
        self.converter.reset();
    }

    /// Forgets everything this session typed. Shared by [`Engine::reset`] and
    /// by a mapping switch, because both leave text on screen that the engine
    /// no longer models.
    fn reset_session(&mut self) {
        self.forget();
        self.clear_run();
        self.ansi_mirror.clear();
        self.committed.clear();
        self.pending_host_chars = 0;
        self.converter.reset();
    }

    /// Installs an ANSI mapping (R-D21).
    ///
    /// A version switch is not a keystroke. The glyphs already on screen were
    /// made by the old table, so the live word is abandoned rather than
    /// re-converted: a mirror recomputed from the new table would claim glyphs
    /// the screen does not have, and the next diff would then erase nothing
    /// and leave the old version's text behind.
    fn install_mapping(&mut self, mapping: AnsiMapping) {
        self.converter = avro_ansi::delphi::Converter::new(mapping.mapping().clone());
        self.mapping = mapping;
        self.reset_session();
    }

    /// `PressPreBaseKar`: a pre-base kar key.
    ///
    /// In Unicode the kar is never emitted on the first press — it is only
    /// armed. Pressing the same kar again commits it, `ী` commits whatever run is
    /// pending, and a different kar replaces it (nothing was visible, so nothing
    /// is lost).
    fn press_pre_base_kar(&mut self, kar: char) -> Emit {
        if kar == B_IIKAR {
            if self.mode == OutputMode::Ansi {
                // `FreezeKarRun`: the ink stays on screen and stays poppable,
                // and the ী is typed after it (capture c006706: `0|‚`).
                self.presses.clear();
                self.armed = None;
                self.can_bind = false;
                return Emit::Type(String::from(B_IIKAR));
            }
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
            if self.mode == OutputMode::Ansi {
                // Every press is ink: a second press types a second copy of
                // the glyph, and one backspace still pops one press
                // (capture c006704, `জ` + `ৈ` + `ৈ` = `R‰‰`).
                self.presses.push(kar);
                self.can_bind = true;
                return Emit::Stream(String::from(kar));
            }
            self.clear_run();
            return Emit::Type(String::from(kar));
        }

        self.clear_run();
        self.presses.push(kar);
        self.armed = Some(kar);
        self.can_bind = true;
        if self.mode == OutputMode::Ansi {
            return Emit::Stream(String::from(kar));
        }
        Emit::Consume
    }

    /// `StreamGlyph`: the glyph a kar gets when it goes to the screen on its
    /// own, before any consonant owns it.
    ///
    /// At a word start the kar key's conversion is the word-initial form; after
    /// a letter it is the attached (jhulanta) form, which Delphi probes with two
    /// consonants — `Convert("কর" + kar)` keeps the first letter, then the kar's
    /// glyph, then the last letter. `জ` + `ৈ` is therefore `R‰`, not `Rˆ`
    /// (captures `c006201`).
    fn stream_glyph(&self, kar: &str) -> String {
        if self.word.shown.is_empty() {
            return self.mapping.convert(kar);
        }
        let first = self.mapping.convert("ক");
        let last = self.mapping.convert("র");
        let mid = self.mapping.convert(&format!("কর{kar}"));
        if mid.len() > first.len() + last.len() && mid.starts_with(&first) && mid.ends_with(&last) {
            mid[first.len()..mid.len() - last.len()].to_owned()
        } else {
            self.mapping.convert(kar)
        }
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
        let edit = if self.mode == OutputMode::Ansi {
            let after = self.converter.convert(&new);
            let edit = diff(&self.ansi_mirror, &after);
            self.ansi_mirror = after;
            edit
        } else {
            diff(&self.previous, &new)
        };
        self.previous = new.clone();
        self.word.shown = new;
        edit
    }

    /// Applies a typed batch. `ansi` is `Some((pending run, binds))` when a
    /// pre-base kar already has ink on screen: `run` is the text that must not
    /// be appended twice, and `binds` says whether the key completed it.
    fn emit(&mut self, text: &str, pass: bool, forget: bool, ansi: Option<(&str, bool)>) -> Edit {
        let old_mirror = self.ansi_mirror.clone();
        if !text.is_empty() {
            self.word.push(text);
            self.word.shown.push_str(text);
        }
        let edit = match ansi {
            Some((_run, binds)) if self.mode == OutputMode::Ansi => {
                if binds {
                    // The consonant took the last press: that glyph is spelled
                    // by the buffer now, the earlier presses stay frozen ink.
                    if let Some(glyph) = self.press_glyphs.last() {
                        self.ink
                            .truncate(self.ink.len().saturating_sub(glyph.len()));
                        self.press_glyphs.pop();
                    }
                }
                let conv = self.converter.convert(&self.word.shown);
                let after = self.ansi_splice(&conv);
                let edit = diff(&old_mirror, &after);
                self.ansi_mirror = after;
                edit
            }
            _ => {
                // The run became real text (or the word ended): the buffer
                // spells it from here on.
                if self.mode == OutputMode::Ansi {
                    self.clear_ink();
                }
                self.finish()
            }
        };
        if forget {
            self.forget();
            if self.mode == OutputMode::Ansi {
                self.ansi_mirror.clear();
            }
        }
        if pass { edit.passing() } else { edit }
    }

    /// `DoBackspace`.
    fn backspace(&mut self) -> Edit {
        // A kar that exists only in memory: one press cancels it and nothing
        // else. The host must not see this backspace.
        let ink_live = self.mode == OutputMode::Ansi && !self.ink.is_empty();
        if (self.armed.is_some() || ink_live) && !self.word.shown.ends_with(B_HASANTA) {
            if self.mode == OutputMode::Ansi {
                // `KarPressAns`: the glyph of the LAST press is what the user
                // sees going away, one press at a time, even when an earlier
                // press of the run is still ink (captures c006902, c006906).
                if let Some(glyph) = self.press_glyphs.last().cloned() {
                    if !glyph.is_empty() && self.ansi_mirror.ends_with(&glyph) {
                        let erase = glyph.encode_utf16().count() as u32;
                        self.ansi_mirror
                            .truncate(self.ansi_mirror.len() - glyph.len());
                        self.ink.truncate(self.ink.len() - glyph.len());
                        self.presses.pop();
                        self.press_glyphs.pop();
                        if self.ink.is_empty() {
                            self.ink_anchor.clear();
                            self.ink_anchor_conv.clear();
                        }
                        match self.presses.last().copied() {
                            Some(kar) => self.armed = Some(kar),
                            None => self.clear_run(),
                        }
                        self.previous = self.word.shown.clone();
                        return Edit::replace(erase, "");
                    }
                }
                // No ink of our own behind the caret: the buffer decides.
                let after = self.converter.convert(&self.word.shown);
                let edit = diff(&self.ansi_mirror, &after);
                self.clear_run();
                self.ansi_mirror = after;
                self.previous = self.word.shown.clone();
                return edit;
            }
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

            // The caret sits behind an already-delimited word. Its glyphs
            // are still on screen, so the engine erases exactly one unit of
            // the committed ledger and re-shapes what survives, instead of
            // letting the host delete one ANSI character of a multi-byte
            // letter.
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
                self.forget();
                self.ansi_mirror.clear();
                return diff_committed(&before, &after);
            }

            let erase: u32 = if self.mode == OutputMode::Ansi {
                let conv = self.converter.convert(&self.word.shown);
                self.ansi_splice(&conv).encode_utf16().count() as u32
            } else {
                self.word
                    .shown
                    .chars()
                    .map(|ch| ch.len_utf16() as u32)
                    .sum()
            };
            self.forget();
            self.ansi_mirror.clear();
            return if erase == 0 {
                Edit::noop()
            } else {
                Edit::replace(erase, "")
            };
        }

        if reph_tail {
            // A reph tail leaves with the consonant it sat on: three
            // characters out, that consonant back.
            let saved = chars[len - 1];
            let tail: String = chars[len - 3..].iter().collect();
            self.word.backspace(3);
            self.word.shown.push(saved);
            self.word.push(&String::from(saved));
            if self.presses.is_empty() {
                self.clear_run();
            }
            if self.mode == OutputMode::Ansi {
                // `DoBackspace`'s reph branch erases the converted width of
                // the tail and types the consonant again (capture c005602:
                // `2|Z`); it is not a diff of the surviving word. The screen
                // is the buffer's conversion afterwards, so the mirror — the
                // baseline the NEXT key diffs against — follows it (c006001).
                let erase = self.mapping.convert(&tail).encode_utf16().count() as u32;
                let insert = self.mapping.convert(&String::from(saved));
                self.previous = self.word.shown.clone();
                self.ansi_mirror = self.converter.convert(&self.word.shown);
                return Edit::replace(erase, insert);
            }
            return self.finish();
        }

        // `AnsiVisualPop` (step 2d): in ANSI the stream *is* the buffer, so a
        // backspace pops the last glyph by deleting the cheapest Unicode tail
        // whose conversion removes it. A conjunct typed as `C` `্` `C` is one
        // glyph, so the pair goes at once: `জ্ক` + backspace → `জ`, one erase.
        // Delphi scans up to six code points and keeps the first strictly
        // cheaper candidate, scoring each by its ANSI diff (`AnsiDiffOps`).
        if self.mode == OutputMode::Ansi {
            let chars: Vec<char> = self.word.shown.chars().collect();
            let mirror = self.ansi_mirror.clone();
            let mut best: Option<(usize, String, u32)> = None;
            for cut in 1..=6.min(chars.len()) {
                if best.as_ref().is_some_and(|(_, _, cost)| *cost <= 1) {
                    break;
                }
                let cand: String = chars[..chars.len() - cut].iter().collect();
                let ansi = if cand.is_empty() {
                    self.ink.clone()
                } else {
                    self.ansi_splice(&self.mapping.convert(&cand))
                };
                let edit = diff(&mirror, &ansi);
                let cost = edit.erase + edit.insert.chars().count() as u32;
                if best
                    .as_ref()
                    .is_none_or(|(_, _, best_cost)| cost < *best_cost)
                {
                    best = Some((chars.len() - cut, ansi, cost));
                }
            }
            if let Some((keep, ansi, _)) = best {
                // An empty winner leaves nothing of ours behind the caret: the
                // wipe below sends that edit itself.
                if keep > 0 {
                    let edit = diff(&mirror, &ansi);
                    self.word.backspace(chars.len() - keep);
                    self.previous = self.word.shown.clone();
                    self.ansi_mirror = ansi;
                    // Keep the stateful converter in sync with the surviving
                    // word, so a backspace that removes a toggleable kar flips
                    // the toggle for an immediate retype (AnsiVisualPop path).
                    let _ = self.converter.convert(&self.word.shown);
                    if self.presses.is_empty() {
                        self.clear_run();
                    }
                    return edit;
                }
            }
        }

        self.word.backspace(delete);
        if self.presses.is_empty() {
            self.clear_run();
        }
        self.finish()
    }

    /// `MyProcessVKeyDown`. Returns the step and whether the word is forgotten
    /// afterwards (a delimiter, or an unmapped key).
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
                if self.mode == OutputMode::Ansi {
                    // The word stays on screen behind the delimiter; the
                    // ledger spells it so a later backspace can erase one
                    // unit with its own ANSI width. The delimiter itself is
                    // the host's, so its presses are counted, not stored.
                    if !run.is_empty() {
                        self.word.push(&run);
                        self.word.shown.push_str(&run);
                    }
                    if !self.word.shown.is_empty() {
                        self.committed = self.word.shown.clone();
                    }
                    self.pending_host_chars += 1;
                }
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
                // ANSI: the run is ink, so only the reph is typed.
                if self.mode == OutputMode::Ansi {
                    return (Emit::Type(reph), false);
                }
                return (Emit::Type(format!("{run}{reph}")), false);
            }

            if key.is_none() {
                // The word ends here: the run becomes standalone text and the
                // host types its own character.
                let run = self.kar_run(false);
                self.clear_run();
                if self.mode == OutputMode::Ansi {
                    return (Emit::TypePass(String::new()), true);
                }
                return (Emit::TypePass(run), true);
            }

            // Any other key ends the run without erasing it.
            let run = self.kar_run(false);
            self.clear_run();
            if self.mode == OutputMode::Ansi {
                // The run is already on screen as ink; the buffer takes only
                // the new text and `AnsiSplice` keeps the ink in place
                // (capture c006706: `0|‚`).
                return (Emit::Type(text.to_owned()), false);
            }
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

    /// `MyProcessVKeyDown`.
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
        if self.mode == OutputMode::Ansi
            && self.word.is_empty()
            && event.vk != VK_SPACE
            && key.is_some()
        {
            // A new word starts against the committed text: the delimiter
            // behind it is no longer the next thing backspace meets.
            self.pending_host_chars = 0;
        }

        // A pending run already has ink on screen in ANSI. The emitted batch
        // must not put that run on screen a second time, and a consonant that
        // binds it re-shapes the ink already there.
        let run = if self.kar_active() {
            self.kar_run(false)
        } else {
            String::new()
        };
        let had_ink = self.mode == OutputMode::Ansi
            && !run.is_empty()
            && self.ansi_mirror != self.converter.convert(&self.word.shown);
        let binds = single_char(key).is_some_and(is_pure_consonant);

        let (emit, forget) = self.dispatch(event.vk, key);

        match emit {
            Emit::Type(text) => {
                let ansi = had_ink.then_some((run.as_str(), binds));
                self.emit(&text, false, forget, ansi)
            }
            Emit::TypePass(text) => {
                if self.mode == OutputMode::Ansi && forget {
                    // The screen already shows the run; the host types only
                    // the delimiter, so this key emits no edit.
                    self.forget();
                    self.ansi_mirror.clear();
                    self.previous = self.word.shown.clone();
                    return Edit::noop();
                }
                self.emit(&text, true, forget, None)
            }
            Emit::Stream(text) => {
                let glyph = self.stream_glyph(&text);
                if glyph.is_empty() {
                    return Edit::swallow();
                }
                if self.ink.is_empty() {
                    self.ink_anchor = self.word.shown.clone();
                    self.ink_anchor_conv = self.mapping.convert(&self.ink_anchor);
                }
                self.press_glyphs.push(glyph.clone());
                self.ink.push_str(&glyph);
                self.ansi_mirror.push_str(&glyph);
                self.previous = self.word.shown.clone();
                Edit::append(glyph)
            }
            Emit::Consume => Edit::swallow(),
            Emit::Pass => {
                if forget {
                    self.forget();
                    self.ansi_mirror.clear();
                }
                self.previous = self.word.shown.clone();
                Edit::noop()
            }
        }
    }
}

/// A committed word can lose its leading kar (`wK` → `K`), so the cheaper
/// of a common-prefix and a common-suffix diff is the one the host must see.
/// A live word never needs this: its kar is not in the buffer until it binds.
fn diff_committed(previous: &str, new: &str) -> Edit {
    let old: Vec<char> = previous.chars().collect();
    let fresh: Vec<char> = new.chars().collect();
    let mut suffix = 0usize;
    while suffix < old.len()
        && suffix < fresh.len()
        && old[old.len() - 1 - suffix] == fresh[fresh.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let suffix_erase: u32 = old[..old.len() - suffix]
        .iter()
        .map(|ch| ch.len_utf16() as u32)
        .sum();
    let suffix_insert: String = fresh[..fresh.len() - suffix].iter().collect();
    let suffix_cost = suffix_erase as usize
        + suffix_insert
            .chars()
            .map(|ch| ch.len_utf16())
            .sum::<usize>();
    let prefix_cost =
        utf16_units(previous) + utf16_units(new) - 2 * common_prefix_units(previous, new);
    if suffix_cost < prefix_cost {
        Edit::replace(suffix_erase, suffix_insert)
    } else {
        diff(previous, new)
    }
}

fn utf16_units(text: &str) -> usize {
    text.chars().map(|ch| ch.len_utf16()).sum()
}

fn common_prefix_units(a: &str, b: &str) -> usize {
    a.chars()
        .zip(b.chars())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x.len_utf16())
        .sum()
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

    /// Replaces the settings.
    pub fn set_settings(&mut self, settings: TypingSettings) {
        self.core.settings = settings;
    }
}

impl Engine for OldEngine {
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
    use crate::key::Modifiers;
    use avro_layout::keymap::{Suffix, legacy_name};

    const KEY_K: u32 = 0x4B;
    const KEY_S: u32 = 0x53;
    const KEY_HASANTA: u32 = 0x47;
    const KEY_IKAR: u32 = 0x49;
    const KEY_EKAR: u32 = 0x45;
    const KEY_AAKAR: u32 = 0x41;
    const KEY_LENGTH_MARK: u32 = 0x4C;
    const KEY_REPH: u32 = 0x52;

    fn layout() -> Layout {
        let mut layout = Layout::new("test-old", "Test");
        let keys: [(u32, &str); 8] = [
            (KEY_K, "ক"),
            (KEY_S, "স"),
            (KEY_HASANTA, "্"),
            (KEY_IKAR, "ি"),
            (KEY_EKAR, "ে"),
            (KEY_AAKAR, "া"),
            (KEY_LENGTH_MARK, "ৗ"),
            (KEY_REPH, "র্"),
        ];
        for (code, text) in keys {
            let name = legacy_name(code, Suffix::Normal).expect("every test key is named");
            layout
                .insert_legacy_key(&name, text)
                .expect("every test key is modelled");
        }
        layout
    }

    fn engine() -> OldEngine {
        OldEngine::new(layout())
    }

    fn press(engine: &mut OldEngine, vk: u32) -> Edit {
        engine.key(KeyEvent {
            vk,
            ch: None,
            modifiers: Modifiers::default(),
            phase: Phase::Down,
        })
    }

    #[test]
    fn test_old_style_pre_base_single_consonant() {
        let mut engine = engine();
        let pending = press(&mut engine, KEY_IKAR);
        assert!(pending.swallow, "the pre-base kar is buffered");
        assert_eq!(engine.pending_kar(), Some('\u{09BF}'));
        assert_eq!(engine.buffer(), "");

        press(&mut engine, KEY_K);
        assert_eq!(engine.buffer(), "\u{0995}\u{09BF}");
        assert_eq!(engine.pending_kar(), None);
    }

    #[test]
    fn test_old_style_pre_base_conjunct() {
        let mut engine = engine();
        press(&mut engine, KEY_IKAR);
        press(&mut engine, KEY_S);
        press(&mut engine, KEY_HASANTA);
        assert_eq!(
            engine.buffer(),
            "\u{09B8}\u{09BF}\u{09CD}",
            "the visible kar stays before the pending hasanta"
        );
        press(&mut engine, KEY_K);
        assert_eq!(engine.buffer(), "\u{09B8}\u{09CD}\u{0995}\u{09BF}");
        assert_eq!(engine.pending_kar(), None);
    }

    #[test]
    fn test_old_style_circumfix_o_kar() {
        let mut engine = engine();
        press(&mut engine, KEY_EKAR);
        press(&mut engine, KEY_K);
        assert_eq!(engine.buffer(), "\u{0995}\u{09C7}");

        press(&mut engine, KEY_AAKAR);
        assert_eq!(engine.buffer(), "\u{0995}\u{09CB}");
    }

    #[test]
    fn test_old_style_circumfix_ou_kar() {
        let mut engine = engine();
        press(&mut engine, KEY_EKAR);
        press(&mut engine, KEY_K);
        assert_eq!(engine.buffer(), "\u{0995}\u{09C7}");

        press(&mut engine, KEY_LENGTH_MARK);
        assert_eq!(engine.buffer(), "\u{0995}\u{09CC}");
    }

    #[test]
    fn test_old_style_reph_after_consonant() {
        let mut engine = engine();
        press(&mut engine, KEY_K);
        press(&mut engine, KEY_REPH);
        assert_eq!(engine.buffer(), "\u{09B0}\u{09CD}\u{0995}");
    }

    #[test]
    fn test_old_style_reph_after_pre_base_kar() {
        // `ি` + `স` binds as `সি`; the reph must move in front of `স` even
        // though the kar is the last character on screen.
        let mut engine = engine();
        press(&mut engine, KEY_IKAR);
        press(&mut engine, KEY_S);
        assert_eq!(engine.buffer(), "\u{09B8}\u{09BF}");
        press(&mut engine, KEY_REPH);
        assert_eq!(
            engine.buffer(),
            "\u{09B0}\u{09CD}\u{09B8}\u{09BF}",
            "the reph goes before the consonant while its kar stays at the end"
        );
    }

    #[test]
    fn test_old_style_backspace_on_pending_kar() {
        let mut engine = engine();
        press(&mut engine, KEY_K);
        press(&mut engine, KEY_IKAR);
        assert_eq!(engine.pending_kar(), Some('\u{09BF}'));

        let edit = engine.key(KeyEvent {
            vk: VK_BACK,
            ch: None,
            modifiers: Modifiers::default(),
            phase: Phase::Down,
        });
        assert!(edit.swallow, "backspace only clears the pending kar");
        assert_eq!(edit.erase, 0);
        assert_eq!(engine.pending_kar(), None);
        assert_eq!(engine.buffer(), "\u{0995}");
    }
}
