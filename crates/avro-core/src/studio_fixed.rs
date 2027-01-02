//! Fixed-layout engine for layouts built with prototype-layout-studio.
//!
//! The studio simulator works on a whole word buffer with a link key, trigger
//! keys, sequence rules, regex rules and orthographic post-processing. This
//! module keeps that state machine and turns each paragraph of the buffer into
//! the single [`Edit`] a shell applies.

use std::collections::{BTreeMap, BTreeSet};

use avro_layout::studio::{StudioLayout, StudioSequence};
use avro_layout::{Layout, LayoutError, LayoutId, TypingStyle};
use regex::Regex;

use crate::typing::{
    AnsiMapping, TypingSettings, VK_BACK, VK_ESCAPE, VK_RETURN, VK_SPACE, VK_TAB, diff,
    hasanta_vowel,
};
use crate::{Edit, Engine, KeyEvent, OutputMode, Phase};

const HASANTA: char = '\u{09CD}';
const ZWNJ: char = '\u{200C}';
const CHANDRABINDU: char = '\u{0981}';
const RA: char = '\u{09B0}';
const REPH: &str = "\u{09B0}\u{09CD}";
const AA_KAAR: char = '\u{09BE}';
const E_KAAR: char = '\u{09C7}';
const OI_KAAR: char = '\u{09C8}';
const O_KAAR: char = '\u{09CB}';
const AU_KAAR: char = '\u{09CC}';
const AU_LENGTH_MARK: char = '\u{09D7}';
const I_KAAR: char = '\u{09BF}';

/// Studio key names mapped to their compact ASCII character, matching the
/// layout studio's Borno export table.
const BORNO_KEY_DEFS: &[(&str, char, char)] = &[
    ("Backquote", '`', '~'),
    ("Digit1", '1', '!'),
    ("Digit2", '2', '@'),
    ("Digit3", '3', '#'),
    ("Digit4", '4', '$'),
    ("Digit5", '5', '%'),
    ("Digit6", '6', '^'),
    ("Digit7", '7', '&'),
    ("Digit8", '8', '*'),
    ("Digit9", '9', '('),
    ("Digit0", '0', ')'),
    ("Minus", '-', '_'),
    ("Equal", '=', '+'),
    ("KeyQ", 'q', 'Q'),
    ("KeyW", 'w', 'W'),
    ("KeyE", 'e', 'E'),
    ("KeyR", 'r', 'R'),
    ("KeyT", 't', 'T'),
    ("KeyY", 'y', 'Y'),
    ("KeyU", 'u', 'U'),
    ("KeyI", 'i', 'I'),
    ("KeyO", 'o', 'O'),
    ("KeyP", 'p', 'P'),
    ("BracketLeft", '[', '{'),
    ("BracketRight", ']', '}'),
    ("Backslash", '\\', '|'),
    ("KeyA", 'a', 'A'),
    ("KeyS", 's', 'S'),
    ("KeyD", 'd', 'D'),
    ("KeyF", 'f', 'F'),
    ("KeyG", 'g', 'G'),
    ("KeyH", 'h', 'H'),
    ("KeyJ", 'j', 'J'),
    ("KeyK", 'k', 'K'),
    ("KeyL", 'l', 'L'),
    ("Semicolon", ';', ':'),
    ("Quote", '\'', '"'),
    ("KeyZ", 'z', 'Z'),
    ("KeyX", 'x', 'X'),
    ("KeyC", 'c', 'C'),
    ("KeyV", 'v', 'V'),
    ("KeyB", 'b', 'B'),
    ("KeyN", 'n', 'N'),
    ("KeyM", 'm', 'M'),
    ("Comma", ',', '<'),
    ("Period", '.', '>'),
    ("Slash", '/', '?'),
];

#[derive(Debug, Clone)]
struct KeyHistoryEntry {
    stroke_token: String,
    emitted_len_chars: usize,
}

#[derive(Debug, Clone)]
struct WordStroke {
    stroke_token: String,
    compact_key: Option<char>,
    direct_value: Option<String>,
}

#[derive(Debug, Clone)]
struct EvalSeg {
    raw_char: Option<char>,
    text: String,
    stroke: Option<(String, bool)>,
}

/// Hasanta state of the fixed layout state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum HasantaState {
    /// No hasanta at the end of the buffer.
    #[default]
    Normal,
    /// A single hasanta is visible and waits for the next key.
    Hasanta,
    /// Two hasanta presses produced a visible hasanta locked by ZWNJ.
    ExplicitHasanta,
}

/// A fixed layout built in prototype-layout-studio.
#[derive(Debug, Clone)]
pub struct StudioFixedEngine {
    layout: LayoutId,
    studio: StudioLayout,
    settings: TypingSettings,
    /// The typing style the session asked for (`FullOldStyle` is strict
    /// forward-only pre-kar buffering; modern keeps the studio reorder).
    style: TypingStyle,
    mode: OutputMode,
    mapping: AnsiMapping,
    converter: avro_ansi::delphi::Converter,
    buffer: String,
    pending_pre_vowel: Option<char>,
    /// Whether the key currently being processed is the dedicated reph key.
    /// A literal `র` followed by a separate hasanta key must stay where it was
    /// typed, so only a key that resolves to the complete reph sequence may
    /// trigger syllable reordering.
    reph_key: bool,
    link_armed: bool,
    hasanta_state: HasantaState,
    history: Vec<KeyHistoryEntry>,
    word_base_buffer: String,
    word_carry_prefix: String,
    word_strokes: Vec<WordStroke>,
    previous_screen: String,
}

impl Default for StudioFixedEngine {
    fn default() -> Self {
        Self::new(Layout::new("studio-fixed", "Studio Fixed"))
    }
}

impl StudioFixedEngine {
    /// A fresh engine on a studio fixed layout.
    #[must_use]
    pub fn new(layout: Layout) -> Self {
        let studio = layout.studio.unwrap_or_default();
        Self {
            layout: layout.id,
            studio,
            settings: TypingSettings::default(),
            style: TypingStyle::Modern,
            mode: OutputMode::Unicode,
            mapping: AnsiMapping::builtin(),
            converter: avro_ansi::delphi::Converter::new(
                avro_ansi::mapping::Mapping::builtin().clone(),
            ),
            buffer: String::new(),
            pending_pre_vowel: None,
            reph_key: false,
            link_armed: false,
            hasanta_state: HasantaState::Normal,
            history: Vec::new(),
            word_base_buffer: String::new(),
            word_carry_prefix: String::new(),
            word_strokes: Vec::new(),
            previous_screen: String::new(),
        }
    }

    /// The layout id the engine was built on.
    #[must_use]
    pub fn layout(&self) -> &LayoutId {
        &self.layout
    }

    /// What the engine currently holds for the word in progress.
    #[must_use]
    pub fn buffer(&self) -> String {
        self.simulator_text()
    }

    /// Replaces the typing settings.
    pub fn set_settings(&mut self, settings: TypingSettings) {
        self.settings = settings;
    }

    /// The typing style in force.
    #[must_use]
    pub fn style(&self) -> TypingStyle {
        self.style
    }

    /// Switches the typing style. A different style starts a new word, because
    /// the half-typed text was shaped by the other style's rules.
    pub fn set_style(&mut self, style: TypingStyle) {
        if style != self.style {
            self.clear_state();
        }
        self.style = style;
    }

    /// Whether this engine runs the strict old-style pre-kar rule.
    fn strict_pre_kar(&self) -> bool {
        self.style == TypingStyle::Old || self.mode == OutputMode::Ansi
    }

    /// Installs an ANSI mapping.
    pub fn set_ansi_mapping(&mut self, mapping: AnsiMapping) {
        self.converter = avro_ansi::delphi::Converter::new(mapping.mapping().clone());
        self.mapping = mapping;
        self.clear_state();
    }

    /// The ANSI mapping in force.
    #[must_use]
    pub fn ansi_mapping(&self) -> &AnsiMapping {
        &self.mapping
    }

    fn clear_state(&mut self) {
        self.converter.reset();
        self.buffer.clear();
        self.pending_pre_vowel = None;
        self.reph_key = false;
        self.link_armed = false;
        self.hasanta_state = HasantaState::Normal;
        self.history.clear();
        self.word_base_buffer.clear();
        self.word_carry_prefix.clear();
        self.word_strokes.clear();
        self.previous_screen.clear();
    }

    fn render(&mut self, text: &str) -> String {
        match self.mode {
            OutputMode::Unicode => text.to_owned(),
            OutputMode::Ansi => self.converter.convert(text),
        }
    }

    fn emit(&mut self, text: String) -> Edit {
        let screen = self.screen_for(&text);
        let edit = diff(&self.previous_screen, &screen);
        self.previous_screen = screen;
        edit
    }

    /// The glyphs the live word puts on screen.
    ///
    /// Old style holds a pre-base kar strictly forward, so the held kar must
    /// not be converted together with the text behind it: the converter would
    /// reorder a logical `চিরি` into `wPwi`, putting the kar back over the
    /// `র`. Converting the buffer alone and appending the kar's own glyph keeps
    /// it at the caret (`wPiw`), which is the character the user typed.
    fn screen_for(&mut self, text: &str) -> String {
        if self.mode == OutputMode::Ansi
            && self.strict_pre_kar()
            && let Some(kar) = self.pending_pre_vowel
            && text.ends_with(kar)
        {
            let keep = text.len() - kar.len_utf8();
            let before = &text[..keep];
            let prefix = self.mapping.convert(before);
            // The held kar is not converted with the text behind it (that
            // would pull it back over the previous consonant), but it still
            // needs the word context before it to choose the initial or
            // medial glyph.
            let kar_glyph = match kar {
                E_KAAR | OI_KAAR => avro_ansi::delphi::convert_pre_base_kar_after(
                    self.mapping.mapping(),
                    kar,
                    before,
                ),
                _ => self.mapping.convert(&kar.to_string()),
            };
            return format!("{prefix}{kar_glyph}");
        }
        self.render(text)
    }

    fn simulator_text(&self) -> String {
        match self.pending_pre_vowel {
            Some(vowel) => format!("{}{vowel}", self.buffer),
            None => self.buffer.clone(),
        }
    }

    fn has_hybrid_borno_regexes(&self) -> bool {
        self.studio.sequences.iter().any(|seq| {
            seq.enabled
                && seq.is_regex
                && !seq.pattern.is_empty()
                && !extract_regex_key_chars(&seq.pattern).is_empty()
        })
    }

    fn process_key_text(&mut self, key_code: &str, shift: bool, altgr: bool) -> String {
        if self.has_hybrid_borno_regexes() {
            return self.process_key_borno_hybrid(key_code, shift, altgr);
        }

        let is_link_key = !self.studio.behaviors.link_key.is_empty()
            && key_code == self.studio.behaviors.link_key;

        // The hasanta key is visible text. One press emits `্` at once;
        // a second press appends ZWNJ so the hasanta stays explicit.
        if is_link_key && !altgr && !shift {
            return self.press_hasanta_key(key_code);
        }

        let (resolved, _layer) = self.resolve_mapping(key_code, shift, altgr);
        let stroke_token = format_stroke_token(key_code, shift, altgr);

        if self.link_armed {
            self.link_armed = false;

            if is_link_key && !shift {
                let link_char = self
                    .studio
                    .keymap
                    .get(key_code)
                    .map(|mapping| mapping.normal.clone())
                    .unwrap_or_default();
                let before_len = self.buffer.chars().count();
                self.emit_mapped_str(&link_char);
                let after_len = self.buffer.chars().count();
                self.history.push(KeyHistoryEntry {
                    stroke_token: key_code.to_string(),
                    emitted_len_chars: after_len.saturating_sub(before_len),
                });
                self.apply_sequences();
                self.apply_orthographic_rules();
                self.sync_word_tail_from_buffer();
                return self.simulator_text();
            }

            let has_explicit_link = self
                .studio
                .keymap
                .get(key_code)
                .map(|mapping| {
                    if shift {
                        !mapping.shift_altgr.is_empty() || !mapping.link_shift.is_empty()
                    } else {
                        !mapping.altgr.is_empty() || !mapping.link_normal.is_empty()
                    }
                })
                .unwrap_or(false);

            if !has_explicit_link {
                let fallback_layer = if shift {
                    avro_layout::StudioKeyLayer::Shift
                } else {
                    avro_layout::StudioKeyLayer::Normal
                };
                let target_ch = self
                    .studio
                    .keymap
                    .get(key_code)
                    .map(|mapping| mapping.get(fallback_layer).to_string())
                    .unwrap_or_default();
                let target_char = crate::typing::single_char(Some(&target_ch));

                let before_target = self.buffer.chars().count();
                if let Some(ch) = target_char {
                    if let Some(vowel) = hasanta_vowel(ch) {
                        // A kar/vowel abandons the visible hasanta: `্` + `া`
                        // is the independent vowel `আ`.
                        if self.buffer.ends_with(HASANTA) {
                            self.buffer.pop();
                            if let Some(last) = self.history.last_mut()
                                && last.stroke_token == self.studio.behaviors.link_key
                                && last.emitted_len_chars > 0
                            {
                                last.emitted_len_chars -= 1;
                            }
                        }
                        self.buffer.push(vowel);
                    } else {
                        // A consonant keeps the visible hasanta so the pair
                        // stays a conjunct cluster (`দ` + `্` + `দ` is `দ্দ`).
                        self.emit_mapped_str(&target_ch);
                    }
                } else {
                    self.emit_mapped_str(&target_ch);
                }
                self.history.push(KeyHistoryEntry {
                    stroke_token: stroke_token.clone(),
                    emitted_len_chars: self.buffer.chars().count().saturating_sub(before_target),
                });
                self.hasanta_state = HasantaState::Normal;

                self.apply_sequences();
                self.apply_orthographic_rules();
                self.sync_word_tail_from_buffer();
                return self.simulator_text();
            }

            // An explicit link value replaces the hasanta already emitted.
            if self.buffer.ends_with(HASANTA) {
                self.buffer.pop();
                if let Some(last) = self.history.last_mut()
                    && last.stroke_token == self.studio.behaviors.link_key
                    && last.emitted_len_chars > 0
                {
                    last.emitted_len_chars -= 1;
                }
            }
            self.hasanta_state = HasantaState::Normal;
        }

        let before_len = self.buffer.chars().count();
        self.emit_mapped_str(&resolved);
        let after_len = self.buffer.chars().count();
        self.history.push(KeyHistoryEntry {
            stroke_token,
            emitted_len_chars: after_len.saturating_sub(before_len),
        });
        self.hasanta_state = if self.buffer.ends_with(HASANTA) {
            HasantaState::Hasanta
        } else {
            HasantaState::Normal
        };

        self.apply_sequences();
        self.apply_orthographic_rules();
        self.sync_word_tail_from_buffer();
        self.simulator_text()
    }

    /// Hasanta key press: show the mark immediately, and turn a second press
    /// into ZWNJ so the conjunct does not merge with the next consonant.
    fn press_hasanta_key(&mut self, key_code: &str) -> String {
        if self.hasanta_state == HasantaState::Hasanta && self.buffer.ends_with(HASANTA) {
            if self.pending_pre_vowel.is_some() {
                // A second hasanta while a pre-base kar is still waiting for
                // the conjunct's final consonant would break that cluster.
                // Swallow the extra press and keep the kar armed (the same
                // rule the old-style reference applies); an ordinary double
                // hasanta without a pending kar still writes ZWNJ below.
                self.link_armed = false;
                return self.simulator_text();
            }
            let before_len = self.buffer.chars().count();
            self.buffer.push(ZWNJ);
            self.history.push(KeyHistoryEntry {
                stroke_token: key_code.to_string(),
                emitted_len_chars: self.buffer.chars().count().saturating_sub(before_len),
            });
            self.hasanta_state = HasantaState::ExplicitHasanta;
            self.link_armed = false;
            self.pending_pre_vowel = None;
            self.sync_word_tail_from_buffer();
            return self.simulator_text();
        }

        self.link_armed = false;
        let (resolved, _layer) = self.resolve_mapping(key_code, false, false);
        let before_len = self.buffer.chars().count();
        self.emit_mapped_str(&resolved);
        self.history.push(KeyHistoryEntry {
            stroke_token: key_code.to_string(),
            emitted_len_chars: self.buffer.chars().count().saturating_sub(before_len),
        });
        self.hasanta_state = HasantaState::Hasanta;
        self.link_armed = true;
        self.apply_sequences();
        self.apply_orthographic_rules();
        self.sync_word_tail_from_buffer();
        self.simulator_text()
    }

    fn process_key_borno_hybrid(&mut self, key_code: &str, shift: bool, altgr: bool) -> String {
        let is_link_key = !self.studio.behaviors.link_key.is_empty()
            && key_code == self.studio.behaviors.link_key;

        if is_link_key && !self.link_armed && !altgr && !shift {
            self.link_armed = true;
            return self.simulator_text();
        }

        let stroke_token = format_stroke_token(key_code, shift, altgr);

        if self.link_armed {
            self.link_armed = false;
            if is_link_key && !shift {
                let compact = stroke_token_to_compact_char(key_code);
                self.word_strokes.push(WordStroke {
                    stroke_token: key_code.to_string(),
                    compact_key: compact,
                    direct_value: None,
                });
                self.word_strokes.push(WordStroke {
                    stroke_token: key_code.to_string(),
                    compact_key: compact,
                    direct_value: None,
                });
            } else {
                let link_val = self
                    .studio
                    .keymap
                    .get(key_code)
                    .map(|mapping| {
                        if shift {
                            if !mapping.shift_altgr.is_empty() {
                                mapping.shift_altgr.clone()
                            } else {
                                mapping.link_shift.clone()
                            }
                        } else if !mapping.altgr.is_empty() {
                            mapping.altgr.clone()
                        } else {
                            mapping.link_normal.clone()
                        }
                    })
                    .unwrap_or_default();

                if !link_val.is_empty() {
                    self.word_strokes.push(WordStroke {
                        stroke_token: format_stroke_token(key_code, shift, true),
                        compact_key: None,
                        direct_value: Some(link_val),
                    });
                } else {
                    let link_code = self.studio.behaviors.link_key.clone();
                    self.word_strokes.push(WordStroke {
                        stroke_token: link_code.clone(),
                        compact_key: stroke_token_to_compact_char(&link_code),
                        direct_value: None,
                    });
                    let base_tok = format_stroke_token(key_code, shift, false);
                    let base_compact = stroke_token_to_compact_char(&base_tok);
                    self.word_strokes.push(WordStroke {
                        stroke_token: base_tok,
                        compact_key: base_compact,
                        direct_value: None,
                    });
                }
            }
        } else if altgr {
            let (val, _layer) = self.resolve_mapping(key_code, shift, true);
            self.word_strokes.push(WordStroke {
                stroke_token,
                compact_key: None,
                direct_value: Some(val),
            });
        } else {
            let compact = stroke_token_to_compact_char(&stroke_token);
            self.word_strokes.push(WordStroke {
                stroke_token,
                compact_key: compact,
                direct_value: None,
            });
        }

        let evaluated = self.evaluate_borno_word();
        self.pending_pre_vowel = None;
        self.buffer = format!("{}{}", self.word_base_buffer, evaluated);
        self.simulator_text()
    }

    fn evaluate_borno_word(&self) -> String {
        let mut mixed_deferred = BTreeSet::new();
        let mut pure_ascii_regexes: Vec<&StudioSequence> = Vec::new();
        let mut mixed_or_bangla_regexes: Vec<&StudioSequence> = Vec::new();
        let mut pure_bangla_regexes: Vec<&StudioSequence> = Vec::new();

        for seq in &self.studio.sequences {
            if !seq.enabled || !seq.is_regex || seq.pattern.is_empty() {
                continue;
            }
            let has_bengali = seq.pattern.chars().any(is_bengali_unicode);
            let ascii_chars = extract_regex_key_chars(&seq.pattern);
            if !has_bengali && !ascii_chars.is_empty() {
                pure_ascii_regexes.push(seq);
            } else {
                mixed_or_bangla_regexes.push(seq);
                if has_bengali && !ascii_chars.is_empty() {
                    mixed_deferred.extend(ascii_chars);
                } else if has_bengali && ascii_chars.is_empty() {
                    pure_bangla_regexes.push(seq);
                }
            }
        }

        let mut segments: Vec<EvalSeg> = Vec::new();
        let strokes = &self.word_strokes;
        let mut i = 0;

        while i < strokes.len() {
            let mut best_seq: Option<&StudioSequence> = None;
            for seq in &self.studio.sequences {
                if !seq.enabled || seq.is_regex || seq.keys.is_empty() {
                    continue;
                }
                if i + seq.keys.len() <= strokes.len() {
                    let matches = seq
                        .keys
                        .iter()
                        .enumerate()
                        .all(|(off, key)| strokes[i + off].stroke_token == *key);
                    if matches
                        && best_seq
                            .map(|best| seq.keys.len() > best.keys.len())
                            .unwrap_or(true)
                    {
                        best_seq = Some(seq);
                    }
                }
            }

            if let Some(seq) = best_seq {
                segments.push(EvalSeg {
                    raw_char: None,
                    text: seq.output.clone(),
                    stroke: None,
                });
                i += seq.keys.len();
                continue;
            }

            let stroke = &strokes[i];
            if let Some(direct) = &stroke.direct_value {
                segments.push(EvalSeg {
                    raw_char: None,
                    text: direct.clone(),
                    stroke: None,
                });
                i += 1;
                continue;
            }

            let (code, shift) = split_stroke_token(&stroke.stroke_token);
            segments.push(EvalSeg {
                raw_char: stroke.compact_key,
                text: String::new(),
                stroke: Some((code, shift)),
            });
            i += 1;
        }

        if !pure_ascii_regexes.is_empty() {
            let mut new_segs: Vec<EvalSeg> = Vec::new();
            let mut pos = 0;
            while pos < segments.len() {
                if segments[pos].raw_char.is_none() {
                    new_segs.push(segments[pos].clone());
                    pos += 1;
                    continue;
                }
                let mut run_end = pos;
                let mut run_str = String::new();
                while run_end < segments.len() {
                    if let Some(ch) = segments[run_end].raw_char {
                        run_str.push(ch);
                        run_end += 1;
                    } else {
                        break;
                    }
                }
                let mut replaced = run_str.clone();
                for seq in &pure_ascii_regexes {
                    replaced = apply_regex_rule(&replaced, &seq.pattern, &seq.output, true);
                }
                if replaced == run_str {
                    for seg in &segments[pos..run_end] {
                        new_segs.push(seg.clone());
                    }
                } else {
                    for ch in replaced.chars() {
                        let token = compact_char_to_stroke_token(ch);
                        let (code, shift) = split_stroke_token(&token);
                        if mixed_deferred.contains(&ch) {
                            new_segs.push(EvalSeg {
                                raw_char: Some(ch),
                                text: String::new(),
                                stroke: Some((code, shift)),
                            });
                        } else {
                            let (mapped, _layer) = self.resolve_mapping(&code, shift, false);
                            let out = if mapped.is_empty() {
                                ch.to_string()
                            } else {
                                mapped
                            };
                            new_segs.push(EvalSeg {
                                raw_char: None,
                                text: out,
                                stroke: None,
                            });
                        }
                    }
                }
                pos = run_end;
            }
            segments = new_segs;
        }

        let mut deferred_map: BTreeMap<char, String> = BTreeMap::new();
        let mut assembled = self.word_carry_prefix.clone();

        for seg in &segments {
            if let Some((code, shift)) = &seg.stroke {
                if let Some(ch) = seg.raw_char {
                    if mixed_deferred.contains(&ch) {
                        deferred_map
                            .entry(ch)
                            .or_insert_with(|| self.resolve_mapping(code, *shift, false).0);
                        assembled.push(ch);
                        continue;
                    }
                }
                let (mapped, _layer) = self.resolve_mapping(code, *shift, false);
                assembled.push_str(&mapped);
            } else {
                assembled.push_str(&seg.text);
            }
        }

        for seq in &mixed_or_bangla_regexes {
            assembled = apply_regex_rule(&assembled, &seq.pattern, &seq.output, true);
        }

        for (raw_ch, mapped) in &deferred_map {
            if assembled.contains(*raw_ch) {
                assembled = assembled.replace(*raw_ch, mapped);
            }
        }

        for seq in &pure_bangla_regexes {
            assembled = apply_regex_rule(&assembled, &seq.pattern, &seq.output, true);
        }

        if self.studio.behaviors.pre_base_vowel_reordering {
            if let Ok(re) = Regex::new(
                r"([\u{09BF}\u{09C7}\u{09C8}])([\u{0995}-\u{09B9}\u{09DC}\u{09DD}\u{09DF}\u{09CE}](?:\u{09CD}[\u{0995}-\u{09B9}\u{09DC}\u{09DD}\u{09DF}\u{09CE}])*)",
            ) {
                assembled = re.replace_all(&assembled, "${2}${1}").into_owned();
            }
        }

        let mut temp = Self {
            layout: self.layout.clone(),
            studio: self.studio.clone(),
            settings: self.settings,
            style: self.style,
            mode: self.mode,
            mapping: self.mapping.clone(),
            converter: self.converter.clone(),
            buffer: assembled,
            pending_pre_vowel: None,
            reph_key: false,
            link_armed: false,
            hasanta_state: HasantaState::Normal,
            history: Vec::new(),
            word_base_buffer: String::new(),
            word_carry_prefix: String::new(),
            word_strokes: Vec::new(),
            previous_screen: String::new(),
        };
        temp.apply_orthographic_rules();
        temp.buffer
    }

    fn sync_word_tail_from_buffer(&mut self) {
        let (base, carry) = split_word_context(&self.buffer);
        self.word_base_buffer = base;
        self.word_carry_prefix = carry;
    }

    fn resolve_mapping(
        &self,
        key_code: &str,
        shift: bool,
        altgr: bool,
    ) -> (String, avro_layout::StudioKeyLayer) {
        let mapping = self.studio.keymap.get(key_code);

        if self.link_armed {
            if let Some(mapping) = mapping {
                if shift {
                    let val = if !mapping.shift_altgr.is_empty() {
                        &mapping.shift_altgr
                    } else {
                        &mapping.link_shift
                    };
                    if !val.is_empty() {
                        return (val.clone(), avro_layout::StudioKeyLayer::ShiftAltGr);
                    }
                    return (mapping.shift.clone(), avro_layout::StudioKeyLayer::Shift);
                }
                let val = if !mapping.altgr.is_empty() {
                    &mapping.altgr
                } else {
                    &mapping.link_normal
                };
                if !val.is_empty() {
                    return (val.clone(), avro_layout::StudioKeyLayer::AltGr);
                }
                return (mapping.normal.clone(), avro_layout::StudioKeyLayer::Normal);
            }
        }

        let layer = if altgr && shift {
            avro_layout::StudioKeyLayer::ShiftAltGr
        } else if altgr {
            avro_layout::StudioKeyLayer::AltGr
        } else if shift {
            avro_layout::StudioKeyLayer::Shift
        } else {
            avro_layout::StudioKeyLayer::Normal
        };

        if let Some(mapping) = mapping {
            let mapped = mapping.get(layer);
            if !mapped.is_empty() {
                return (mapped.to_string(), layer);
            }
        }

        if !altgr {
            let stroke = format_stroke_token(key_code, shift, false);
            let triggers = &self.studio.trigger_keys;
            let value = if triggers.e_kaar == stroke {
                "\u{09C7}"
            } else if triggers.i_kaar == stroke {
                "\u{09BF}"
            } else if triggers.oi_kaar == stroke {
                "\u{09C8}"
            } else if triggers.aa_kaar == stroke {
                "\u{09BE}"
            } else if triggers.au_kaar == stroke {
                "\u{09CC}"
            } else if triggers.reph == stroke {
                "\u{09B0}\u{09CD}"
            } else if triggers.hasanta == stroke {
                "\u{09CD}"
            } else {
                ""
            };
            if !value.is_empty() {
                return (value.to_owned(), layer);
            }
        }

        (String::new(), layer)
    }

    fn emit_mapped_str(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if text == REPH {
            self.reph_key = true;
            // The reph belongs after a complete syllable. A pre-base kar still
            // waiting in memory (old style after a consonant) is committed at
            // the caret before the reph, so the inserted reph can then find
            // that syllable's base consonant.
            if let Some(vowel) = self.pending_pre_vowel.take() {
                self.buffer.push(vowel);
            }
        }

        // Old style is forward-only for ordinary syllables: every pre-base kar
        // waits at the caret for the consonant that follows it and never moves
        // back over an already typed letter. The only reordering is a conjunct
        // that keeps growing across a hasanta, where the kar moves behind the
        // new consonant so the cluster stays a valid Unicode conjunct.
        if self.strict_pre_kar() {
            for ch in text.chars() {
                if self.studio.behaviors.pre_base_vowel_reordering && is_pre_base_vowel(ch) {
                    self.pending_pre_vowel = Some(ch);
                    continue;
                }
                let held = self.pending_pre_vowel.take();
                if let Some(vowel) = held {
                    if ch == HASANTA {
                        // A hasanta keeps the cluster open: the kar stays
                        // pending behind the visible hasanta instead of being
                        // wedged between the consonant and `্`. The next
                        // consonant in the chain claims it at the end.
                        self.buffer.push(ch);
                        self.pending_pre_vowel = Some(vowel);
                    } else {
                        // A consonant takes the kar forward: the kar is stored
                        // after it, which is the logical (visual) order an
                        // 8-bit font renders (`ক` + `ি` -> `কি`).
                        self.buffer.push(ch);
                        self.buffer.push(vowel);
                    }
                } else {
                    self.buffer.push(ch);
                }
                if self.studio.behaviors.pre_base_vowel_reordering
                    && is_bengali_consonant(ch)
                    && !self.reph_key
                {
                    self.shift_pre_base_vowel_across_conjunct();
                }
            }
            return;
        }

        for ch in text.chars() {
            if self.studio.behaviors.pre_base_vowel_reordering && is_pre_base_vowel(ch) {
                if let Some(prev) = self.pending_pre_vowel.take() {
                    self.buffer.push(prev);
                }
                // Normal logical-order typing puts the kar after its own
                // consonant (`ক` then `ি`). Bind it at once, so the next
                // consonant cannot claim it (`কিন্তু`, not `কন্তিু`). A kar
                // typed at a word start or after a vowel still waits for the
                // consonant that follows it.
                if self
                    .buffer
                    .chars()
                    .next_back()
                    .is_some_and(is_bengali_consonant)
                {
                    self.buffer.push(ch);
                } else {
                    self.pending_pre_vowel = Some(ch);
                }
                continue;
            }

            self.buffer.push(ch);

            if let Some(vowel) = self.pending_pre_vowel {
                if is_bengali_consonant(ch) {
                    self.buffer.push(vowel);
                    self.pending_pre_vowel = None;
                } else if ch != HASANTA {
                    self.buffer.pop();
                    self.buffer.push(vowel);
                    self.buffer.push(ch);
                    self.pending_pre_vowel = None;
                }
            }
            if self.studio.behaviors.pre_base_vowel_reordering
                && is_bengali_consonant(ch)
                && !self.reph_key
            {
                self.shift_pre_base_vowel_across_conjunct();
            }
        }
    }

    fn shift_pre_base_vowel_across_conjunct(&mut self) {
        let mut chars: Vec<char> = self.buffer.chars().collect();
        let len = chars.len();
        if len >= 4 {
            let last = chars[len - 1];
            let previous = chars[len - 4];
            if is_bengali_consonant(last) && is_bengali_consonant(previous) {
                if chars[len - 2] == HASANTA && is_pre_base_vowel(chars[len - 3]) {
                    // `C` + kar + hasanta + `C`: move the kar behind the new
                    // consonant, so `ি` + `ষ` + `্` + `ক` becomes `ষ্কি`.
                    let vowel = chars[len - 3];
                    chars[len - 3] = HASANTA;
                    chars[len - 2] = last;
                    chars[len - 1] = vowel;
                    self.buffer = chars.into_iter().collect();
                } else if chars[len - 3] == HASANTA && is_pre_base_vowel(chars[len - 2]) {
                    // Normal order `C` + hasanta + kar + `C` (old style keeps
                    // the kar at the caret until the cluster finishes): bring
                    // the new consonant in front of the kar, so `ক` + `্` +
                    // `ষ` + `ি` stays the valid conjunct `ক্ষি`.
                    chars.swap(len - 2, len - 1);
                    self.buffer = chars.into_iter().collect();
                }
            }
        }
    }

    fn apply_sequences(&mut self) {
        let mut best_match: Option<&StudioSequence> = None;
        for seq in &self.studio.sequences {
            if !seq.enabled || seq.is_regex || seq.keys.is_empty() {
                continue;
            }
            if self.history.len() >= seq.keys.len() {
                let slice = &self.history[self.history.len() - seq.keys.len()..];
                let matches = slice
                    .iter()
                    .zip(seq.keys.iter())
                    .all(|(entry, key)| entry.stroke_token == *key);
                if matches
                    && best_match
                        .map(|best| seq.keys.len() > best.keys.len())
                        .unwrap_or(true)
                {
                    best_match = Some(seq);
                }
            }
        }

        if let Some(seq) = best_match {
            let seq_len = seq.keys.len();
            let chars_to_remove: usize = self.history[self.history.len() - seq_len..]
                .iter()
                .map(|entry| entry.emitted_len_chars)
                .sum();
            // A pre-base kar typed before a sequence-matched conjunct is
            // emitted together with the first consonant of the sequence, so it
            // sits at the end of the buffer after the hasanta/consonant swap
            // (for example `ে` + `ক` + `্` + `ষ` -> `ক্ষে`). The sequence rule
            // only stands for the consonant cluster; carry the trailing
            // pre-base kar over the replacement instead of erasing it with the
            // consonants the rule consumed.
            let chars: Vec<char> = self.buffer.chars().collect();
            let total = chars.len();
            let protected = chars
                .iter()
                .rev()
                .take_while(|ch| is_pre_base_vowel(**ch))
                .count();
            let removable = chars_to_remove
                .saturating_sub(protected)
                .min(total.saturating_sub(protected));
            let keep_prefix = total.saturating_sub(protected + removable);
            let mut rebuilt: String = chars[..keep_prefix].iter().collect();
            rebuilt.push_str(&seq.output);
            rebuilt.extend(chars[total - protected..].iter());
            self.buffer = rebuilt;
            let start = self.history.len() - seq_len;
            self.history.drain(start..);
            self.history.push(KeyHistoryEntry {
                stroke_token: format!("SEQ:{}", seq.keys.join("+")),
                emitted_len_chars: seq.output.chars().count(),
            });
        }

        for seq in &self.studio.sequences {
            if !seq.enabled || !seq.is_regex || seq.pattern.is_empty() {
                continue;
            }
            self.buffer = apply_regex_rule(&self.buffer, &seq.pattern, &seq.output, false);
        }
    }

    fn apply_orthographic_rules(&mut self) {
        if self.buffer.chars().count() >= 2 {
            let mut chars: Vec<char> = self.buffer.chars().collect();
            let len = chars.len();
            if chars[len - 2] == HASANTA {
                if let Some(independent) = hasanta_vowel(chars[len - 1]) {
                    chars.truncate(len - 2);
                    chars.push(independent);
                    self.buffer = chars.into_iter().collect();
                }
            }
        }

        if self.studio.behaviors.compound_vowels {
            if self.buffer.ends_with(&format!("{E_KAAR}{AA_KAAR}")) {
                self.pop_chars(2);
                self.buffer.push(O_KAAR);
            } else if self.buffer.ends_with(&format!("{E_KAAR}{AU_LENGTH_MARK}")) {
                self.pop_chars(2);
                self.buffer.push(AU_KAAR);
            }
        }

        if self.studio.behaviors.vowel_composition
            && self.buffer.ends_with(&format!("\u{0985}{AA_KAAR}"))
        {
            self.pop_chars(2);
            self.buffer.push('\u{0986}');
        }

        if self.studio.behaviors.reph_rule && self.reph_key {
            self.reorder_reph_to_syllable_front();
        }
        self.reph_key = false;

        if self.studio.behaviors.chandrabindu_fix {
            let mut chars: Vec<char> = self.buffer.chars().collect();
            let len = chars.len();
            if len >= 2 && chars[len - 2] == CHANDRABINDU && is_vowel_sign_or_mark(chars[len - 1]) {
                chars.swap(len - 2, len - 1);
                self.buffer = chars.into_iter().collect();
            }
        }
    }

    /// Moves a trailing Reph (`র` + hasanta) to the front of its syllable.
    ///
    /// The Reph key appends the canonical `র্` sequence to whatever the user
    /// has typed. Bengali writes a reph before the consonant it governs, even
    /// when that consonant already carries a dependent vowel sign or a modifier
    /// (`ষি` + `র্` becomes `র্ষি`, not `ষির্`). Walk backward over the trailing
    /// vowel signs and modifiers to the base consonant, extend left across the
    /// rest of the conjunct chain (`স্ক`), and insert the reph at that cluster
    /// start while leaving the vowel signs and modifiers at the end.
    ///
    /// A Reph at a word start, after an independent vowel, or after a bare
    /// hasanta has no consonant cluster to move in front of, so it stays at the
    /// end of the text.
    fn reorder_reph_to_syllable_front(&mut self) {
        let mut chars: Vec<char> = self.buffer.chars().collect();
        let len = chars.len();
        if len < 2 || chars[len - 2] != RA || chars[len - 1] != HASANTA {
            return;
        }
        let tail_start = len - 2;
        let mut base_end = tail_start;
        while base_end > 0 && is_reph_trailing_mark(chars[base_end - 1]) {
            base_end -= 1;
        }
        if base_end == 0 || !is_bengali_consonant(chars[base_end - 1]) {
            return;
        }
        let cluster_start = conjunct_cluster_start(&chars, base_end - 1);
        chars.truncate(tail_start);
        chars.insert(cluster_start, HASANTA);
        chars.insert(cluster_start, RA);
        self.buffer = chars.into_iter().collect();
    }

    fn handle_backspace(&mut self) {
        self.link_armed = false;
        if self.pending_pre_vowel.take().is_some() {
            return;
        }
        self.buffer.pop();
        if let Some(last) = self.history.last_mut() {
            if last.emitted_len_chars > 1 {
                last.emitted_len_chars -= 1;
            } else {
                self.history.pop();
            }
        }
        self.hasanta_state = if self.buffer.ends_with(HASANTA) {
            HasantaState::Hasanta
        } else if self.buffer.ends_with(ZWNJ) {
            HasantaState::ExplicitHasanta
        } else {
            HasantaState::Normal
        };
        let (base, carry) = split_word_context(&self.buffer);
        self.word_base_buffer = base;
        self.word_carry_prefix = carry;
        self.word_strokes.clear();
    }

    fn pop_chars(&mut self, count: usize) {
        for _ in 0..count {
            self.buffer.pop();
        }
    }

    fn press(&mut self, event: &KeyEvent) -> Edit {
        if event.modifiers.win || event.modifiers.ctrl != event.modifiers.alt {
            return Edit::noop();
        }
        if is_ignorable_modifier_key(event.vk) {
            return Edit::noop();
        }

        match event.vk {
            VK_BACK => {
                self.handle_backspace();
                self.emit(self.simulator_text())
            }
            // Space, Enter, Tab and Escape end the fixed-layout word in memory.
            // They never swallow the key: the host owns the delimiter or the
            // navigation action and inserts or performs it itself.
            VK_SPACE | VK_RETURN | VK_TAB | VK_ESCAPE => {
                self.clear_state();
                Edit::noop()
            }
            _ => {
                if is_caret_moving_key(event.vk) {
                    self.clear_state();
                    return Edit::noop();
                }
                let Some(key_code) = avro_layout::studio::studio_key_name(event.vk) else {
                    return Edit::noop();
                };
                let known = self.studio.keymap.contains_key(&key_code)
                    || self.studio.behaviors.link_key == key_code;
                if !known {
                    return Edit::noop();
                }
                let is_letter = key_code.starts_with("Key");
                let caps = event.modifiers.caps_lock && !self.settings.ignore_caps_lock;
                let shift = if is_letter {
                    event.modifiers.shift != caps
                } else {
                    event.modifiers.shift
                };
                let altgr = event.modifiers.alt && event.modifiers.ctrl;
                let text = self.process_key_text(&key_code, shift, altgr);
                let edit = self.emit(text);
                if edit.is_noop() {
                    Edit::swallow()
                } else {
                    edit
                }
            }
        }
    }
}

impl Engine for StudioFixedEngine {
    fn key(&mut self, event: KeyEvent) -> Edit {
        match event.phase {
            Phase::Down => self.press(&event),
            Phase::Up | Phase::Test => Edit::noop(),
        }
    }

    fn reset(&mut self) {
        self.clear_state();
    }

    fn set_layout(&mut self, layout: LayoutId) -> Result<(), LayoutError> {
        if layout == self.layout {
            Ok(())
        } else {
            Err(LayoutError::UnknownLayout(layout.as_str().to_owned()))
        }
    }

    fn set_mode(&mut self, mode: OutputMode) {
        if mode != self.mode {
            self.clear_state();
        }
        self.mode = mode;
    }

    fn set_ansi_mapping(&mut self, mapping: AnsiMapping) {
        StudioFixedEngine::set_ansi_mapping(self, mapping);
    }
}

fn format_stroke_token(key_code: &str, shift: bool, altgr: bool) -> String {
    match (shift, altgr) {
        (true, true) => format!("Shift+AltGr+{key_code}"),
        (false, true) => format!("AltGr+{key_code}"),
        (true, false) => format!("Shift+{key_code}"),
        (false, false) => key_code.to_string(),
    }
}

fn split_stroke_token(token: &str) -> (String, bool) {
    if let Some(rest) = token.strip_prefix("Shift+") {
        (rest.to_string(), true)
    } else {
        (token.to_string(), false)
    }
}

fn split_word_context(prefix: &str) -> (String, String) {
    let chars: Vec<char> = prefix.chars().collect();
    let mut cut = chars.len();
    while cut > 0 && !chars[cut - 1].is_whitespace() {
        cut -= 1;
    }
    (chars[..cut].iter().collect(), chars[cut..].iter().collect())
}

fn is_bengali_unicode(ch: char) -> bool {
    ('\u{0980}'..='\u{09FF}').contains(&ch)
}

fn compact_char_to_stroke_token(ch: char) -> String {
    for &(code, normal, shift) in BORNO_KEY_DEFS {
        if normal == ch {
            return code.to_string();
        }
        if shift == ch {
            return format!("Shift+{code}");
        }
    }
    ch.to_string()
}

fn stroke_token_to_compact_char(token: &str) -> Option<char> {
    if token.starts_with("Shift+AltGr+") || token.starts_with("AltGr+") {
        return None;
    }
    if let Some(code) = token.strip_prefix("Shift+") {
        return BORNO_KEY_DEFS
            .iter()
            .find(|&&(name, _, _)| name == code)
            .map(|&(_, _, shift)| shift);
    }
    BORNO_KEY_DEFS
        .iter()
        .find(|&&(name, _, _)| name == token)
        .map(|&(_, normal, _)| normal)
}

fn extract_regex_key_chars(pattern: &str) -> BTreeSet<char> {
    let mut out = BTreeSet::new();
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    let mut in_quantifier = false;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\\' && i + 1 < chars.len() {
            let next = chars[i + 1];
            i += 2;
            if next == 'u' {
                i = (i + 4).min(chars.len());
                continue;
            }
            if next == 'x' {
                i = (i + 2).min(chars.len());
                continue;
            }
            if !matches!(
                next,
                'd' | 'D'
                    | 'w'
                    | 'W'
                    | 's'
                    | 'S'
                    | 'b'
                    | 'B'
                    | 'n'
                    | 'r'
                    | 't'
                    | 'f'
                    | 'v'
                    | '0'
                    | 'p'
                    | 'P'
            ) && (compact_char_to_stroke_token(next) != next.to_string()
                || next.is_ascii_alphanumeric())
            {
                out.insert(next);
            }
            continue;
        }
        if ch == '$' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
            i += 2;
            continue;
        }
        if ch == '{' {
            in_quantifier = true;
            i += 1;
            continue;
        }
        if ch == '}' {
            in_quantifier = false;
            i += 1;
            continue;
        }
        if !in_quantifier
            && !matches!(
                ch,
                '(' | ')'
                    | '['
                    | ']'
                    | '.'
                    | '*'
                    | '+'
                    | '?'
                    | '^'
                    | '$'
                    | '|'
                    | '{'
                    | '}'
                    | '-'
                    | ':'
                    | '='
                    | '<'
                    | '>'
                    | '!'
            )
            && ch.is_ascii()
        {
            out.insert(ch);
        }
        i += 1;
    }
    out
}

fn to_rust_regex_replacement(pattern: &str, output: &str) -> String {
    let has_group = pattern.contains('(');
    let chars: Vec<char> = output.chars().collect();
    let mut out = String::with_capacity(output.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
            if has_group {
                out.push_str("${");
                out.push(chars[i + 1]);
                out.push('}');
            }
            i += 2;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn apply_regex_rule(input: &str, pattern: &str, output: &str, global_mode: bool) -> String {
    let compiled = if global_mode || pattern.ends_with('$') {
        pattern.to_string()
    } else {
        format!("{pattern}$")
    };
    let Ok(re) = Regex::new(&compiled) else {
        return input.to_string();
    };
    let replacement = to_rust_regex_replacement(pattern, output);
    if global_mode {
        re.replace_all(input, replacement.as_str()).into_owned()
    } else {
        re.replace(input, replacement.as_str()).into_owned()
    }
}

fn is_pre_base_vowel(ch: char) -> bool {
    matches!(ch, I_KAAR | E_KAAR | OI_KAAR)
}

fn is_bengali_consonant(ch: char) -> bool {
    matches!(
        ch,
        '\u{0995}'..='\u{09B9}' | '\u{09DC}' | '\u{09DD}' | '\u{09DF}' | '\u{09CE}'
    )
}

fn is_vowel_sign_or_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{09BE}'..='\u{09CC}' | '\u{09D7}' | '\u{0982}' | '\u{0983}'
    )
}

/// A mark that may sit between the final consonant of a syllable and a reph
/// typed after it: a dependent vowel sign, chandrabindu, anusvara, visarga or
/// nukta. The reph is placed before the consonant that owns these marks.
fn is_reph_trailing_mark(ch: char) -> bool {
    is_vowel_sign_or_mark(ch) || matches!(ch, CHANDRABINDU | '\u{09BC}')
}

/// The index where the consonant cluster ending at `start` begins.
///
/// A single consonant is its own cluster. For a conjunct (`স্ক`, `ক্ষ্ম`) every
/// immediately preceding `hasanta + consonant` pair belongs to the same
/// cluster, so a reph goes before the first consonant of the whole chain. An
/// explicit ZWNJ/ZWJ is a deliberate break, so the walk stops there.
fn conjunct_cluster_start(chars: &[char], mut start: usize) -> usize {
    while start >= 2 && chars[start - 1] == HASANTA && is_bengali_consonant(chars[start - 2]) {
        start -= 2;
    }
    start
}

fn is_ignorable_modifier_key(vk: u32) -> bool {
    matches!(
        vk,
        0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0x14 | 0x90 | 0x91 | 0xA0..=0xA5
    )
}

fn is_caret_moving_key(vk: u32) -> bool {
    matches!(
        vk,
        0x21 | 0x22 | 0x23 | 0x24 | 0x25 | 0x26 | 0x27 | 0x28 | 0x2D | 0x2E
    )
}

#[cfg(test)]
fn fixed_key(vk: u32) -> KeyEvent {
    KeyEvent::key(vk, Phase::Down)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::KeyboardMode;
    use crate::{KeyEvent, Modifiers, Phase, Session};

    fn layout(fixture: &str) -> Layout {
        let document = match fixture {
            "bijoy-layout" => include_str!("../../../tests/fixtures/studio/bijoy-layout.json"),
            "borno" => include_str!("../../../tests/fixtures/studio/borno.json"),
            "jatiya" => include_str!("../../../tests/fixtures/studio/jatiya.json"),
            other => panic!("unknown studio fixture {other}"),
        };
        avro_layout::load_json(document.as_bytes()).expect("studio fixed layout parses")
    }

    fn apply_edit(document: &mut String, edit: &Edit) {
        let units: Vec<u16> = document.encode_utf16().collect();
        let keep = units.len().saturating_sub(edit.erase as usize);
        let mut text = String::from_utf16(&units[..keep]).expect("a prefix of valid text");
        text.push_str(&edit.insert);
        *document = text;
    }

    fn press(session: &mut Session, document: &mut String, token: &str) {
        let mut shift = false;
        let mut key = token;
        if let Some(rest) = token.strip_prefix("Shift+") {
            shift = true;
            key = rest;
        }
        let vk = avro_layout::studio::studio_vk(key).expect("a studio key name");
        let event = KeyEvent {
            vk,
            ch: None,
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            phase: Phase::Down,
        };
        let edit = session.key(event);
        apply_edit(document, &edit);
    }

    fn bangla_session(fixture: &str) -> Session {
        let mut session = Session::new(layout(fixture)).expect("studio fixed layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        session
    }

    /// A Bangla session in one typing style. A studio layout takes either
    /// style (`Session::set_style` accepts both on this route).
    fn styled_session(fixture: &str, style: TypingStyle) -> Session {
        let mut session = bangla_session(fixture);
        session
            .set_style(style)
            .expect("a studio layout takes either style");
        session
    }

    #[test]
    fn test_old_style_no_backward_swap_after_consonant() {
        // `ি` `চ` `র` `ি` `দ` `ন`: the second kar is typed after `র` but belongs
        // to the upcoming `দ`. Old style holds it forward, so `র` is never
        // rewritten into `চি রি` and the word completes as `চিরদিন`.
        let mut session = styled_session("jatiya", TypingStyle::Old);
        let mut document = String::new();
        for token in ["KeyD", "KeyY", "KeyV", "KeyD", "KeyL", "KeyB"] {
            press(&mut session, &mut document, token);
        }
        assert_eq!(
            document, "\u{099A}\u{09BF}\u{09B0}\u{09A6}\u{09BF}\u{09A8}",
            "old style must keep the kar forward, not swap it back over `র`"
        );

        // The step that used to swap is the kar press after `র`.
        let mut session = styled_session("jatiya", TypingStyle::Old);
        let mut document = String::new();
        for token in ["KeyD", "KeyY", "KeyV"] {
            press(&mut session, &mut document, token);
        }
        let before = document.clone();
        press(&mut session, &mut document, "KeyD");
        assert!(
            document.starts_with(&before),
            "the kar press must not rewrite text behind it: {before:?} then {document:?}"
        );
        assert_eq!(document, "\u{099A}\u{09BF}\u{09B0}\u{09BF}");

        // The next consonant claims the held kar forward.
        press(&mut session, &mut document, "KeyL");
        assert_eq!(
            document, "\u{099A}\u{09BF}\u{09B0}\u{09A6}\u{09BF}",
            "`দ` takes the pending kar, it does not sit before it"
        );
    }

    #[test]
    fn test_old_style_pre_kar_after_vowel_no_swap() {
        // An independent vowel is never a kar host: a pre-base kar typed after
        // it stays at the caret and binds the upcoming consonant instead.
        for (vowel_key, shift, vowel) in [("KeyF", true, "\u{0985}"), ("KeyF", false, "\u{09BE}")] {
            for (kar, kar_char) in [
                ("KeyD", '\u{09BF}'),
                ("KeyC", '\u{09C7}'),
                ("Shift+KeyC", '\u{09C8}'),
            ] {
                let mut session = styled_session("jatiya", TypingStyle::Old);
                let mut document = String::new();
                press_modified(&mut session, &mut document, vowel_key, shift);
                assert_eq!(document, vowel);
                let before = document.clone();
                press(&mut session, &mut document, kar);
                assert!(
                    document.starts_with(&before),
                    "{kar} after {vowel_key} must not reorder the vowel: {document:?}"
                );
                press(&mut session, &mut document, "KeyJ");
                let ka = '\u{0995}';
                assert_eq!(
                    document,
                    format!("{vowel}{ka}{kar_char}"),
                    "the consonant comes first, with its kar after it"
                );
                // The kar landed after the consonant, so reading backwards the
                // last character is the kar and the one before it the consonant.
                let tail: Vec<char> = document.chars().rev().take(2).collect();
                assert_eq!(tail[0], kar_char, "the kar ends the syllable: {document:?}");
                assert_eq!(
                    tail[1], ka,
                    "the consonant comes before its kar: {document:?}"
                );
            }
        }
    }

    fn v2_mapping() -> avro_ansi::mapping::Mapping {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/ansi_mappings/V2 (Bijoy Modern).json"
        );
        let text = std::fs::read_to_string(path).expect("V2 mapping file is readable");
        avro_ansi::mapping::Mapping::from_json(&text).expect("V2 mapping parses")
    }

    #[test]
    fn old_style_ansi_held_pre_kar_uses_the_medial_variant() {
        let mut session = styled_session("jatiya", TypingStyle::Old);
        session.set_mode(OutputMode::Ansi);
        session.set_ansi_mapping(AnsiMapping::new(v2_mapping()));
        let mut document = String::new();

        // মেতে: kar then consonant for each syllable (`ে`, `ম`, `ে`, `ত`...).
        press(&mut session, &mut document, "KeyC");
        press(&mut session, &mut document, "KeyM");
        assert_eq!(document, "\u{2020}g", "first e-kar is initial");

        // The second e-kar waits at the caret after `মে`, so it is medial.
        press(&mut session, &mut document, "KeyC");
        assert_eq!(document, "\u{2020}g\u{2021}", "held e-kar is medial");

        press(&mut session, &mut document, "KeyK");
        assert_eq!(
            document, "\u{2020}g\u{2021}Z",
            "completed word keeps both forms"
        );

        // হৈচৈ: a held oi-kar after `হৈ` is medial too.
        let mut session = styled_session("jatiya", TypingStyle::Old);
        session.set_mode(OutputMode::Ansi);
        session.set_ansi_mapping(AnsiMapping::new(v2_mapping()));
        let mut document = String::new();
        press(&mut session, &mut document, "Shift+KeyC");
        press(&mut session, &mut document, "KeyI");
        assert_eq!(document, "\u{02C6}n", "first oi-kar is initial");
        press(&mut session, &mut document, "Shift+KeyC");
        assert_eq!(document, "\u{02C6}n\u{2030}", "held oi-kar is medial");
        press(&mut session, &mut document, "KeyY");
        assert_eq!(
            document, "\u{02C6}n\u{2030}P",
            "completed word keeps both forms"
        );
    }

    #[test]
    fn modern_style_binds_a_kar_typed_after_its_consonant() {
        // Normal order: `ক` `ি` `ন` `্` `ত` `ু`. The i-kar belongs to `ক`; the
        // next consonant and its conjunct must not take it (`কন্তিু`).
        let mut session = styled_session("bijoy-layout", TypingStyle::Modern);
        let mut document = String::new();
        for token in ["KeyJ", "KeyD", "KeyB", "KeyG", "KeyK", "KeyS"] {
            press(&mut session, &mut document, token);
        }
        assert_eq!(document, "\u{0995}\u{09BF}\u{09A8}\u{09CD}\u{09A4}\u{09C1}");

        // `দ` `ে` `খ`: the e-kar stays on `দ`.
        let mut session = styled_session("bijoy-layout", TypingStyle::Modern);
        let mut document = String::new();
        for token in ["KeyL", "KeyC", "Shift+KeyJ"] {
            press(&mut session, &mut document, token);
        }
        assert_eq!(document, "\u{09A6}\u{09C7}\u{0996}");

        // `ক` `ৈ` `ক` `ে`: oi-kar and e-kar stay on the consonant they follow.
        let mut session = styled_session("bijoy-layout", TypingStyle::Modern);
        let mut document = String::new();
        for token in ["KeyJ", "Shift+KeyC", "KeyJ", "KeyC"] {
            press(&mut session, &mut document, token);
        }
        assert_eq!(document, "\u{0995}\u{09C8}\u{0995}\u{09C7}");
    }

    #[test]
    fn modern_style_keeps_the_studio_reordering() {
        // The strict path is old-style only: modern still swaps the kar in front
        // of its consonant, which is what the studio preview draws.
        let mut session = styled_session("jatiya", TypingStyle::Modern);
        let mut document = String::new();
        for token in ["KeyD", "KeyY"] {
            press(&mut session, &mut document, token);
        }
        assert_eq!(
            document, "\u{099A}\u{09BF}",
            "modern emits the consonant first with its kar after it"
        );
        // Typing a consonant-first still reorders in modern style.
        let mut session = styled_session("jatiya", TypingStyle::Modern);
        let mut document = String::new();
        for token in ["KeyJ", "KeyD"] {
            press(&mut session, &mut document, token);
        }
        assert_eq!(document, "\u{0995}\u{09BF}");
    }

    /// One press with an explicit Shift state, for the independent vowels that
    /// sit on a letter's shift layer.
    fn press_modified(session: &mut Session, document: &mut String, key: &str, shift: bool) {
        let vk = avro_layout::studio::studio_vk(key).expect("a studio key name");
        let event = KeyEvent {
            vk,
            ch: None,
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            phase: Phase::Down,
        };
        let edit = session.key(event);
        apply_edit(document, &edit);
    }

    #[test]
    fn studio_fixed_presets_type_their_mapped_keys() {
        for fixture in ["borno", "bijoy-layout", "jatiya"] {
            for (tokens, expected) in [
                (&["KeyJ"][..], "\u{0995}"),
                (
                    &["KeyJ", "KeyG", "Shift+KeyN"][..],
                    "\u{0995}\u{09CD}\u{09B7}",
                ),
                (&["KeyC", "KeyJ"][..], "\u{0995}\u{09C7}"),
                (&["Shift+KeyF", "KeyF"][..], "\u{0986}"),
                (&["KeyG", "KeyJ"][..], "\u{09CD}\u{0995}"),
                (&["KeyJ", "KeyG"][..], "\u{0995}\u{09CD}"),
                (&["KeyC", "KeyG", "KeyJ"][..], "\u{09CD}\u{0995}\u{09C7}"),
                (&["Shift+KeyA", "KeyJ"][..], "\u{09B0}\u{09CD}\u{0995}"),
                (&["KeyJ", "Shift+KeyA"][..], "\u{09B0}\u{09CD}\u{0995}"),
                (&["KeyN", "Shift+KeyG"][..], "\u{09B8}\u{0964}"),
                (&["KeyD", "KeyJ"][..], "\u{0995}\u{09BF}"),
                (&["KeyJ", "KeyD"][..], "\u{0995}\u{09BF}"),
                (&["KeyF"][..], "\u{09BE}"),
                (&["Shift+KeyF"][..], "\u{0985}"),
            ] {
                let mut session = bangla_session(fixture);
                let mut document = String::new();
                for token in tokens {
                    press(&mut session, &mut document, token);
                }
                assert_eq!(document, expected, "{fixture}: {tokens:?}");
            }
        }
    }

    #[test]
    fn space_ends_the_word_so_the_next_key_starts_fresh() {
        let mut session = bangla_session("borno");
        let mut document = String::new();
        press(&mut session, &mut document, "KeyJ");
        assert_eq!(document, "\u{0995}");
        press(&mut session, &mut document, "KeyG");
        assert_eq!(
            document, "\u{0995}\u{09CD}",
            "the hasanta is visible at once"
        );
        // The space is the host's; the engine still has to drop its word.
        let edit = session.key(KeyEvent::key(VK_SPACE, Phase::Down));
        apply_edit(&mut document, &edit);
        assert!(
            document == "\u{0995}\u{09CD}",
            "the space itself belongs to the host"
        );
        document.push(' ');
        press(&mut session, &mut document, "KeyJ");
        assert_eq!(document, "\u{0995}\u{09CD} \u{0995}");
    }

    #[test]
    fn backspace_removes_the_last_character_of_the_word() {
        let mut session = bangla_session("borno");
        let mut document = String::new();
        press(&mut session, &mut document, "KeyJ");
        press(&mut session, &mut document, "Shift+KeyF");
        assert_eq!(document, "\u{0995}\u{0985}");
        let edit = session.key(KeyEvent::key(VK_BACK, Phase::Down));
        apply_edit(&mut document, &edit);
        assert_eq!(document, "\u{0995}");
    }

    #[test]
    fn test_fixed_layout_arrow_keys_passthrough() {
        let layout = layout("jatiya");
        let consonant = avro_layout::studio::studio_vk("KeyJ").expect("KeyJ");
        for vk in [0x25, 0x27, 0x26, 0x28] {
            let mut engine = StudioFixedEngine::new(layout.clone());
            let typed = engine.key(fixed_key(consonant));
            assert_eq!(typed.insert, "\u{0995}");
            let edit = engine.key(fixed_key(vk));
            assert!(!edit.swallow, "arrow key {vk:#x} must not be swallowed");
            assert!(edit.is_noop(), "arrow key {vk:#x} must not edit text");
            assert!(
                engine.buffer().is_empty(),
                "the word ended at the caret move"
            );
        }
    }

    #[test]
    fn test_fixed_layout_space_commits_and_emits_space() {
        let mut session = bangla_session("jatiya");
        let mut document = String::new();
        press(&mut session, &mut document, "KeyJ");
        assert_eq!(document, "\u{0995}");
        let edit = session.key(fixed_key(VK_SPACE));
        assert!(
            !edit.swallow,
            "Space must reach the host and insert a space"
        );
        assert!(edit.is_noop(), "the host types the space itself");
        apply_edit(&mut document, &edit);
        document.push(' ');
        assert_eq!(document, "\u{0995} ");
        assert!(
            session.fixed_word().is_none_or(|word| word.is_empty()),
            "Space ends the fixed word"
        );
    }

    #[test]
    fn test_fixed_layout_backspace_erases_character() {
        let mut session = bangla_session("jatiya");
        let mut document = String::new();
        press(&mut session, &mut document, "KeyJ");
        assert_eq!(document, "\u{0995}");
        let edit = session.key(fixed_key(VK_BACK));
        assert!(edit.swallow, "the engine replaces the text it typed");
        assert_eq!(edit.erase, 1);
        assert!(edit.insert.is_empty());
        apply_edit(&mut document, &edit);
        assert!(document.is_empty(), "Backspace removes the typed character");
    }

    #[test]
    fn test_fixed_layout_suggestions_in_both_unicode_and_ansi() {
        // `Shift+KeyF`, `KeyF`, `KeyM` spell `আম` in the studio keymap. The
        // candidate list must be built for the typed Bengali prefix in BOTH
        // Unicode and ANSI output modes.
        for mode in [OutputMode::Unicode, OutputMode::Ansi] {
            let mut session = bangla_session("bijoy-layout");
            session.set_mode(mode);
            let mut document = String::new();
            for token in ["Shift+KeyF", "KeyF", "KeyM"] {
                press(&mut session, &mut document, token);
            }
            assert_eq!(session.fixed_word().as_deref(), Some("আম"), "{mode:?}");
            let list = session
                .suggestion(&crate::SuggestionOptions::default())
                .expect("fixed suggestions in both modes");
            let texts: Vec<String> = list.texts().map(str::to_owned).collect();
            assert!(list.candidates().len() > 1, "{mode:?}: {texts:?}");
            assert!(
                texts.iter().any(|word| word == "আমার"),
                "{mode:?}: {texts:?}"
            );
        }
    }

    #[test]
    fn test_no_stray_backspaces_during_normal_typing() {
        // Normal fixed-layout typing of `বাংলা` is append-only: every key emits
        // an insertion with `erase == 0`, so the shell never injects a
        // synthetic backspace mid-word (which browsers mishandle).
        for mode in [OutputMode::Unicode, OutputMode::Ansi] {
            let mut session = bangla_session("bijoy-layout");
            session.set_mode(mode);
            let mut document = String::new();
            for token in ["KeyH", "KeyF", "Shift+KeyQ", "Shift+KeyV", "KeyF"] {
                let vk = avro_layout::studio::studio_vk(token.trim_start_matches("Shift+"))
                    .expect("studio key");
                let shift = token.starts_with("Shift+");
                let event = KeyEvent {
                    vk,
                    ch: None,
                    modifiers: Modifiers {
                        shift,
                        ..Modifiers::default()
                    },
                    phase: Phase::Down,
                };
                let edit = session.key(event);
                assert_eq!(edit.erase, 0, "{mode:?}: {token} must not erase mid-word");
                apply_edit(&mut document, &edit);
            }
            match mode {
                OutputMode::Unicode => assert_eq!(document, "বাংলা"),
                // ANSI output is the Bijoy-encoded glyph stream for the same word.
                OutputMode::Ansi => assert_eq!(document, "evsjv"),
            }
        }
    }

    #[test]
    fn test_fixed_layout_tab_passthrough() {
        let mut engine = StudioFixedEngine::new(layout("jatiya"));
        let consonant = avro_layout::studio::studio_vk("KeyJ").expect("KeyJ");
        let typed = engine.key(fixed_key(consonant));
        assert_eq!(typed.insert, "\u{0995}");
        let edit = engine.key(fixed_key(VK_TAB));
        assert!(!edit.swallow, "Tab must reach the host");
        assert!(edit.is_noop(), "Tab must not edit text");
        assert!(engine.buffer().is_empty(), "Tab ends the fixed word");
    }

    #[test]
    fn a_studio_fixed_session_has_no_candidates_and_no_preview() {
        let mut session = bangla_session("borno");
        let vk = avro_layout::studio::studio_vk("KeyJ").expect("KeyJ");
        let edit = session.key(KeyEvent::key(vk, Phase::Down));
        assert_eq!(edit.insert, "\u{0995}");
        assert!(!session.is_phonetic());
        assert!(!session.is_composing());
        assert!(session.keys().is_none());
        assert!(session.preview().is_none());
        let list = session
            .suggestion(&crate::SuggestionOptions::default())
            .expect("a fixed layout suggests words for its typed prefix");
        assert_eq!(list.candidates()[0].text(), "\u{0995}");
        assert!(list.len() > 1);
    }
}
