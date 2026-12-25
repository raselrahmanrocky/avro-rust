//! The phonetic engine: Avro Phonetic's grammar over the keys typed since the
//! word began (plan §2.2, `clsE2BCharBased.pas`).
//!
//! [`avro_phonetic::translate`] turns a key sequence into Bengali; this module
//! owns everything around that call that `rupantor` does not model: which keys
//! reach the buffer, what a space or an enter commits, what a backspace
//! removes, and the one [`Edit`] each key returns.
//!
//! The Pascal original (`TE2BCharBased`) is a word processor wrapped round a
//! dictionary search. `EnglishT` is the ASCII typed so far, `NewBanglaText` is
//! what the grammar makes of it, `PrevBanglaT` is what is already on screen, and
//! `ParseAndSendNow` sends the difference between the last two. The dictionary
//! half -- the candidate list, the abbreviation table, the search over a shipped
//! dictionary -- belongs to a shell (`avro_dict`, plan WP-04.4); what is ported
//! here is the char-based path Avro takes with `PhoneticMode = 'CHAR'`, which is
//! also the only path a head-less shell has.
//!
//! One key is one [`Edit`], and the edit is the difference between the previous
//! and the new rendering of the word (`ParseAndSendNow`), so a key that changes
//! a vowel or completes a conjunct rewrites the tail it touched and nothing
//! else.

use avro_layout::{Layout, LayoutError, LayoutId};

use crate::chars::{B_HASANTA, B_R, is_pure_consonant};
use crate::settings::PhoneticSettings;
use crate::studio_phonetic::StudioPhoneticTranslator;
use crate::typing::{
    AnsiMapping, TypingSettings, VK_BACK, VK_RETURN, VK_SPACE, VK_TAB, diff, is_caret_moving_key,
    is_ignorable_modifier_key,
};
use crate::{Edit, Engine, KeyEvent, OutputMode, Phase, State};

/// How much of the committed text is remembered (`CommittedBanglaT`).
///
/// The Pascal keeps the last 500 characters so that a backspace at the start of
/// a word can repair a reph it typed into the word before; nothing older is
/// ever read.
const COMMITTED_LEN: usize = 500;

/// The Windows numpad decimal key.
const VK_DECIMAL: u32 = 0x6E;

/// The phonetic engine: the Avro Phonetic grammar, one key at a time.
///
/// The layout is carried for the shell's benefit -- the grammar does not read
/// it -- so [`layout`](Self::layout) answers with the id the session was built
/// on, the way the fixed engines answer with theirs.
#[derive(Debug, Clone)]
pub struct PhoneticEngine {
    state: State,
    settings: TypingSettings,
    phonetic: PhoneticSettings,
    mapping: AnsiMapping,
    /// The ASCII keys typed since the word began (`EnglishT`).
    keys: String,
    /// What the engine has put on screen for that word (`PrevBanglaT`), in
    /// logical Unicode order whatever the output mode.
    shown: String,
    /// The same word as the shell has it: `shown` in Unicode mode, the Bijoy
    /// bytes in ANSI mode. Edits are differences of this string.
    screen: String,
    /// Translator for a studio-built phonetic layout, if this is one.
    studio: Option<StudioPhoneticTranslator>,
}

impl Default for PhoneticEngine {
    fn default() -> Self {
        Self::new(Layout::new(
            LayoutId::from("avro-phonetic"),
            "Avro Phonetic",
        ))
    }
}

impl PhoneticEngine {
    /// A fresh engine on `layout`, Unicode output, default settings.
    #[must_use]
    pub fn new(layout: Layout) -> Self {
        let studio = layout
            .studio
            .as_ref()
            .filter(|studio| studio.engine == avro_layout::StudioEngine::Phonetic)
            .map(|studio| StudioPhoneticTranslator::new(&studio.phonetic));
        Self {
            state: State {
                layout: layout.id,
                ..State::default()
            },
            settings: TypingSettings::default(),
            phonetic: PhoneticSettings::default(),
            mapping: AnsiMapping::builtin(),
            keys: String::new(),
            shown: String::new(),
            screen: String::new(),
            studio,
        }
    }

    /// The layout id the session was built on.
    #[must_use]
    pub fn layout(&self) -> &LayoutId {
        &self.state.layout
    }

    /// The engine state, for tests and crash reports.
    #[must_use]
    pub fn state(&self) -> &State {
        &self.state
    }

    /// The settings the engine reads. `IgnoreCapsLock` is the one that changes
    /// a key: with it on, Caps Lock no longer shifts a letter.
    pub fn set_settings(&mut self, settings: TypingSettings) {
        self.settings = settings;
    }

    /// The settings in force.
    #[must_use]
    pub fn settings(&self) -> TypingSettings {
        self.settings
    }

    /// Replaces the phonetic options (candidate sources, commit keys).
    pub fn set_phonetic_settings(&mut self, phonetic: PhoneticSettings) {
        self.phonetic = phonetic;
    }

    /// The phonetic options in force.
    #[must_use]
    pub fn phonetic_settings(&self) -> PhoneticSettings {
        self.phonetic
    }

    /// Installs an ANSI mapping (R-D21). The phonetic path converts whole words
    /// with the built-in Bijoy table, so the engine keeps the mapping for
    /// [`ansi_mapping`](Self::ansi_mapping) and does not read it while typing.
    pub fn set_ansi_mapping(&mut self, mapping: AnsiMapping) {
        self.mapping = mapping;
    }

    /// The ANSI mapping the engine was given.
    #[must_use]
    pub fn ansi_mapping(&self) -> &AnsiMapping {
        &self.mapping
    }

    /// The keys typed since the word began: the `EnglishT` a preview window
    /// shows above its candidate list.
    #[must_use]
    pub fn keys(&self) -> &str {
        &self.keys
    }

    /// The candidate list for the word being typed.
    ///
    /// Built on demand rather than on every key: a shell that shows no
    /// candidate window never pays for it, and a shell that does pays only
    /// when it repaints.
    #[must_use]
    pub fn suggestion(&self, options: &crate::SuggestionOptions<'_>) -> crate::Suggestion {
        crate::suggestion::suggest_with_phonetic(&self.keys, self.translated(), options)
    }

    fn translated(&self) -> String {
        match &self.studio {
            Some(translator) => translator.translate(&self.keys),
            None => avro_phonetic::translate(&self.keys),
        }
    }

    /// The text the grammar currently makes of [`keys`](Self::keys).
    #[must_use]
    pub fn preview(&self) -> String {
        self.translated()
    }

    /// Whether a word is in progress: keys typed and not yet committed, or a
    /// word still on screen.
    ///
    /// A shell asks this to decide whether a boundary key has anything to
    /// finish. After `Space` or `Enter` the answer is `false`, because the
    /// engine has already cleared both buffers in `finish_word`; a shell that
    /// still believed otherwise would eat the key that follows (R-D43).
    #[must_use]
    pub fn is_composing(&self) -> bool {
        !self.keys.is_empty() || !self.shown.is_empty()
    }

    /// Tells the engine that `text` is what the document now shows for the
    /// word in progress, without changing the keys.
    ///
    /// A shell that let the user pick another spelling with the arrow keys
    /// rewrites the composition itself. The next keystroke is still a diff
    /// against what is on screen, so the engine has to be told what that is;
    /// otherwise its next edit erases the word it expected instead of the one
    /// the user is looking at. The keys stay as typed, so the pick still
    /// names the same word for Space, Enter and the tables.
    pub fn adopt(&mut self, text: &str) {
        self.shown = text.to_owned();
        self.screen = self.render(text);
    }

    /// Drops the half-typed word, keeping the committed text.
    pub(crate) fn finish_word(&mut self) {
        self.keys.clear();
        self.shown.clear();
        self.screen.clear();
        self.state.word.clear();
        self.state.dead_key = None;
        self.state.boundary = true;
    }

    /// What the shell has on screen for `text`, in the current mode.
    fn render(&self, text: &str) -> String {
        match self.state.mode {
            OutputMode::Unicode => text.to_owned(),
            // `OutputIsBijoy = 'YES'`: the same word as Bijoy bytes, which is
            // also what the erase counts are measured in.
            OutputMode::Ansi => avro_ansi::to_ansi(text, avro_ansi::AnsiVariant::Bijoy2000)
                .unwrap_or_else(|_| text.to_owned()),
        }
    }

    /// Renders the current buffer and sends the difference (`ParseAndSendNow`).
    fn retype(&mut self) -> Edit {
        let text = self.translated();
        let screen = self.render(&text);
        let edit = diff(&self.screen, &screen);
        self.shown = text;
        self.screen = screen;
        if edit.is_noop() {
            // The key was consumed even though the word did not change (a dead
            // key that draws nothing yet), so the host must not type it.
            return Edit::swallow();
        }
        edit
    }

    /// `AddStr`: one more key for the word being typed.
    fn add(&mut self, text: &str) -> Edit {
        self.keys.push_str(text);
        self.retype()
    }

    /// `ProcessSpace`: the word is done, and the host types the space.
    fn space(&mut self) -> Edit {
        if self.state.mode != OutputMode::Ansi {
            let word = self.shown.clone();
            self.commit(&word);
        }
        self.finish_word();
        // `Block := False`: the space itself belongs to the host.
        Edit {
            commit: true,
            ..Edit::noop()
        }
    }

    /// `ProcessEnter`: like a space, in either mode.
    fn enter(&mut self) -> Edit {
        let word = self.shown.clone();
        self.commit(&word);
        self.finish_word();
        Edit {
            commit: true,
            ..Edit::noop()
        }
    }

    /// Appends `word` and a space to the committed tail.
    fn commit(&mut self, word: &str) {
        self.state.committed.push_str(word);
        self.state.committed.push(' ');
        let over = self
            .state
            .committed
            .chars()
            .count()
            .saturating_sub(COMMITTED_LEN);
        if over > 0 {
            let cut = self
                .state
                .committed
                .char_indices()
                .nth(over)
                .map_or(self.state.committed.len(), |(at, _)| at);
            self.state.committed.drain(..cut);
        }
    }

    /// `DoBackspace`: a key out of the buffer, or a character off the screen.
    fn backspace(&mut self) -> Edit {
        if !self.keys.is_empty() {
            self.keys.pop();
            // A reph at the end of the word has lost its consonant: it goes back
            // to being the bare consonant (`IsPureConsonent` + `b_R` + `b_Hasanta`).
            if let Some((erase, consonant)) = self.dissolve_reph() {
                return Edit::replace(erase, consonant.to_string());
            }
            return self.retype();
        }

        if !self.screen.is_empty() {
            // The word has no keys left, so the whole of it goes; the committed
            // text is kept for the repair at the start of the next press.
            let erase = self.screen.chars().map(|ch| ch.len_utf16() as u32).sum();
            self.shown.clear();
            self.screen.clear();
            return Edit::replace(erase, "");
        }

        if self.state.mode == OutputMode::Ansi {
            return Edit::noop();
        }

        // Nothing of this word is left: the character before the caret belongs
        // to the word already committed.
        self.backspace_committed()
    }

    /// Dissolves a reph at the end of the word, if there is one.
    ///
    /// Returns the UTF-16 units to erase and the consonant to type in their
    /// place. The engine has already dropped the reph from its buffers.
    fn dissolve_reph(&mut self) -> Option<(u32, char)> {
        let mut chars: Vec<char> = self.shown.chars().collect();
        let len = chars.len();
        if len < 3 {
            return None;
        }
        let consonant = chars[len - 1];
        if chars[len - 2] != B_HASANTA || chars[len - 3] != B_R || !is_pure_consonant(consonant) {
            return None;
        }
        let tail: String = chars[len - 3..].iter().collect();
        let ink = self.render(&tail);
        let erase: u32 = ink.chars().map(|ch| ch.len_utf16() as u32).sum();
        chars.truncate(len - 3);
        chars.push(consonant);
        self.shown = chars.into_iter().collect();
        // The screen loses the same ink the edit erases (a reph and its
        // consonant are three characters in Unicode and need not be in ANSI).
        let keep = self
            .screen
            .chars()
            .count()
            .saturating_sub(ink.chars().count());
        let cut = self
            .screen
            .char_indices()
            .nth(keep)
            .map_or(self.screen.len(), |(at, _)| at);
        self.screen.truncate(cut);
        self.screen.push_str(&self.render(&consonant.to_string()));
        Some((erase, consonant))
    }

    /// One character off the committed text.
    fn backspace_committed(&mut self) -> Edit {
        let mut chars: Vec<char> = self.state.committed.chars().collect();
        let len = chars.len();
        if len == 0 {
            return Edit::noop();
        }
        // The same repair, one word back: `র` `্` consonant is one syllable on
        // screen, so it comes off as one.
        if len >= 3
            && chars[len - 2] == B_HASANTA
            && chars[len - 3] == B_R
            && is_pure_consonant(chars[len - 1])
        {
            let consonant = chars[len - 1];
            chars.truncate(len - 3);
            chars.push(consonant);
            self.state.committed = chars.into_iter().collect();
            return Edit::replace(3, consonant.to_string());
        }
        let last = chars.pop().expect("the tail is not empty");
        self.state.committed = chars.into_iter().collect();
        Edit::replace(last.len_utf16() as u32, "")
    }

    /// The text one key event types, if it types one.
    fn key_text(&self, event: &KeyEvent) -> Option<String> {
        // A shell that already resolved the character (macOS, IBus, a TSF `ch`)
        // hands over the best answer there is.
        if let Some(ch) = event.ch {
            return Some(ch.to_string());
        }
        let logical = if self.settings.ignore_caps_lock {
            event.modifiers.shift
        } else {
            // `IsLogicalShift`: Caps Lock is a shift for a letter.
            event.modifiers.shift != event.modifiers.caps_lock
        };
        char_for(event.vk, event.modifiers.shift, logical).map(String::from)
    }
}

impl Engine for PhoneticEngine {
    fn key(&mut self, event: KeyEvent) -> Edit {
        // Only a press types; a release and a query belong to the host.
        if event.phase != Phase::Down {
            return Edit::noop();
        }

        // A shortcut, not typing: the caret may be about to move, so the word
        // is dropped and the key goes on to the host.
        if event.modifiers.ctrl || event.modifiers.alt || event.modifiers.win {
            self.finish_word();
            self.state.committed.clear();
            return Edit::noop();
        }

        if is_ignorable_modifier_key(event.vk) {
            return Edit::noop();
        }

        match event.vk {
            VK_SPACE => return self.space(),
            VK_RETURN => return self.enter(),
            VK_TAB => {
                // Focus is about to move: the half-typed word stays on screen.
                self.finish_word();
                return Edit::noop();
            }
            VK_BACK => return self.backspace(),
            // `VK_INSERT`: consumed, and nothing else.
            0x2D => return Edit::swallow(),
            _ => {}
        }

        if is_caret_moving_key(event.vk) {
            self.finish_word();
            return Edit::noop();
        }

        // The main-keyboard period and the numpad decimal produce the same
        // character, but they are different keys in the canonical layout.
        // The Delphi reference sends the numpad key through the `.`` escape;
        // the grammar then emits a literal full stop instead of a danda.
        if event.vk == VK_DECIMAL {
            return self.add(".`");
        }

        match self.key_text(&event) {
            Some(text) => {
                let non_joiner = self
                    .studio
                    .as_ref()
                    .is_some_and(|translator| text.chars().any(|ch| translator.is_non_joiner(ch)));
                if non_joiner {
                    self.finish_word();
                    return Edit {
                        commit: true,
                        ..Edit::noop()
                    };
                }
                self.add(&text)
            }
            None => Edit::noop(),
        }
    }

    fn reset(&mut self) {
        self.finish_word();
        self.state.reset();
    }

    fn set_layout(&mut self, layout: LayoutId) -> Result<(), LayoutError> {
        self.state.layout = layout;
        self.finish_word();
        Ok(())
    }

    fn set_mode(&mut self, mode: OutputMode) {
        if mode != self.state.mode {
            // The word on screen was written in the other encoding.
            self.finish_word();
        }
        self.state.mode = mode;
    }

    fn set_ansi_mapping(&mut self, mapping: AnsiMapping) {
        PhoneticEngine::set_ansi_mapping(self, mapping);
    }
}

/// The character a virtual key types, in the US punctuation Avro's table is
/// written against.
///
/// `letters` is the shift state a *letter* sees (`IsLogicalShift`, so Caps Lock
/// counts); `shift` is the true one, which punctuation and digits use.
fn char_for(vk: u32, shift: bool, letters: bool) -> Option<char> {
    const DIGITS_SHIFTED: [char; 10] = [')', '!', '@', '#', '$', '%', '^', '&', '*', '('];
    const PUNCTUATION: [(u32, char, char); 12] = [
        (0xBA, ';', ':'),
        (0xBB, '=', '+'),
        (0xBC, ',', '<'),
        (0xBD, '-', '_'),
        (0xBE, '.', '>'),
        (0xBF, '/', '?'),
        (0xC0, '`', '~'),
        (0xDB, '[', '{'),
        (0xDC, '\\', '|'),
        (0xDD, ']', '}'),
        (0xDE, '\'', '"'),
        (0xE2, '\\', '|'),
    ];

    match vk {
        0x41..=0x5A => {
            let base = b'a' + (vk - 0x41) as u8;
            Some(if letters {
                base.to_ascii_uppercase()
            } else {
                base
            } as char)
        }
        0x30..=0x39 => Some(if shift {
            DIGITS_SHIFTED[(vk - 0x30) as usize]
        } else {
            char::from_u32(b'0' as u32 + (vk - 0x30)).expect("a digit is a character")
        }),
        // The numpad types digits whatever the style, which is the one place
        // `NumPadBangla` does not apply.
        0x60..=0x69 => char::from_u32(b'0' as u32 + (vk - 0x60)),
        0x6A => Some('*'),
        0x6B => Some('+'),
        0x6D => Some('-'),
        0x6E => Some('.'),
        0x6F => Some('/'),
        _ => PUNCTUATION
            .iter()
            .find(|(code, _, _)| *code == vk)
            .map(|(_, plain, shifted)| if shift { *shifted } else { *plain }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Modifiers;

    fn engine() -> PhoneticEngine {
        PhoneticEngine::default()
    }

    /// Types `keys` as plain character events, one key at a time.
    fn type_keys(engine: &mut PhoneticEngine, keys: &str) -> Vec<Edit> {
        keys.chars()
            .map(|ch| engine.key(KeyEvent::text(ch)))
            .collect()
    }

    /// Replays edits onto a document, the way a shell would.
    fn document(edits: &[Edit]) -> String {
        let mut text = String::new();
        for edit in edits {
            let keep = text.chars().count().saturating_sub(edit.erase as usize);
            let cut = text
                .char_indices()
                .nth(keep)
                .map_or(text.len(), |(at, _)| at);
            text.truncate(cut);
            text.push_str(&edit.insert);
        }
        text
    }

    #[test]
    fn keys_accumulate_into_one_word() {
        let mut engine = engine();
        let edits = type_keys(&mut engine, "kotha");

        assert_eq!(engine.keys(), "kotha");
        assert_eq!(document(&edits), "কথা");
        assert!(
            edits.iter().all(|edit| edit.swallow),
            "every key is consumed"
        );
    }

    #[test]
    fn the_canonical_initial_ya_rules_have_exact_unicode_output() {
        for (keys, expected) in [
            ("y", "\u{09DF}"),
            ("Y", "\u{09DF}"),
            ("yy", "\u{09DF}\u{09CD}\u{09AF}"),
            ("YY", "\u{09DF}\u{09DF}"),
            ("yZ", "\u{09CD}\u{09AF}"),
        ] {
            let mut engine = engine();
            let edits = type_keys(&mut engine, keys);
            assert_eq!(document(&edits), expected, "keys: {keys}");
        }
    }

    #[test]
    fn the_canonical_punctuation_keys_have_exact_unicode_output() {
        let mut colon = engine();
        let edits = type_keys(&mut colon, ":");
        assert_eq!(document(&edits), "ঃ");

        let mut colon_pair = engine();
        let edits = type_keys(&mut colon_pair, ":`");
        assert_eq!(document(&edits), ":");

        let mut period = engine();
        let edits = type_keys(&mut period, ".");
        assert_eq!(document(&edits), "\u{0964}");

        let mut double_period = engine();
        let edits = type_keys(&mut double_period, "..");
        assert_eq!(document(&edits), "\u{0965}");

        let mut triple_period = engine();
        let edits = type_keys(&mut triple_period, "...");
        assert_eq!(document(&edits), ".");
    }

    #[test]
    fn period_forms_stay_in_the_composition() {
        for (keys, expected) in [
            ("ami.", "\u{0986}\u{09AE}\u{09BF}\u{0964}"),
            ("ami..", "\u{0986}\u{09AE}\u{09BF}\u{0965}"),
            ("ami...", "\u{0986}\u{09AE}\u{09BF}."),
        ] {
            let mut engine = engine();
            let edits = type_keys(&mut engine, keys);
            assert_eq!(document(&edits), expected, "keys: {keys}");
            assert_eq!(engine.preview(), expected, "preview: {keys}");
            assert!(engine.is_composing(), "{keys} keeps the composition");
        }
    }

    #[test]
    fn a_symbol_after_a_word_stays_with_the_word() {
        let mut engine = engine();
        let edits = type_keys(&mut engine, "ami@");
        assert_eq!(document(&edits), "\u{0986}\u{09AE}\u{09BF}@");
        assert_eq!(engine.preview(), "\u{0986}\u{09AE}\u{09BF}@");
        assert!(edits.iter().all(|edit| edit.swallow));
    }

    #[test]
    fn the_iso_extra_key_types_backslash() {
        assert_eq!(char_for(0xE2, false, false), Some('\\'));
        assert_eq!(char_for(0xE2, true, false), Some('|'));
    }

    #[test]
    fn the_borno_hasanta_sequences_have_exact_unicode_output() {
        for (keys, expected) in [
            (",", ","),
            (",,", "\u{09CD}"),
            (",.", "\u{09CD}\u{200C}"),
            (",..", "\u{09CD}\u{200D}"),
            ("k,,k", "\u{0995}\u{09CD}\u{0995}"),
            ("k,.k", "\u{0995}\u{09CD}\u{200C}\u{0995}"),
            ("k,..k", "\u{0995}\u{09CD}\u{200D}\u{0995}"),
            ("k,,a", "\u{0995}\u{09CD}\u{09BE}"),
            ("k,.a", "\u{0995}\u{09CD}\u{200C}\u{09BE}"),
            ("k,..a", "\u{0995}\u{09CD}\u{200D}\u{09BE}"),
        ] {
            let mut engine = engine();
            let edits = type_keys(&mut engine, keys);
            assert_eq!(document(&edits), expected, "keys: {keys}");
        }
    }

    #[test]
    fn the_colon_sequences_have_exact_unicode_output() {
        for (keys, expected) in [
            (":", "\u{0983}"),
            ("::", "\u{0983}\u{0983}"),
            (":::", "\u{0983}\u{0983}\u{0983}"),
            ("::::", "\u{0983}\u{0983}\u{0983}\u{0983}"),
            (":`", ":"),
            ("::`", "\u{0983}:"),
            (":::`", "\u{0983}\u{0983}:"),
            (":k", "\u{0983}\u{0995}"),
            (",k", ",\u{0995}"),
        ] {
            let mut engine = engine();
            let edits = type_keys(&mut engine, keys);
            assert_eq!(document(&edits), expected, "keys: {keys}");
        }
    }

    #[test]
    fn the_numpad_decimal_is_distinct_from_the_main_period() {
        let mut engine = engine();

        let edit = engine.key(KeyEvent::key(VK_DECIMAL, Phase::Down));

        assert_eq!(edit.insert, ".");
        assert_eq!(engine.keys(), ".`");
    }

    #[test]
    fn a_reph_is_two_letters_and_a_consonant() {
        let mut engine = engine();
        let edits = type_keys(&mut engine, "rrk");

        assert_eq!(document(&edits), "র\u{09CD}ক");
    }

    #[test]
    fn backspace_dissolves_a_reph_instead_of_leaving_it_behind() {
        let mut engine = engine();
        type_keys(&mut engine, "rrk");

        let edit = engine.key(KeyEvent::key(VK_BACK, Phase::Down));

        // The whole `র্ক` is one syllable on screen: it goes as one, and the
        // consonant it sat on comes back.
        assert_eq!(edit.erase, 3);
        assert_eq!(edit.insert, "ক");
        assert_eq!(engine.keys(), "rr");
    }

    #[test]
    fn the_last_backspace_takes_the_whole_word() {
        let mut engine = engine();
        type_keys(&mut engine, "k");

        let edit = engine.key(KeyEvent::key(VK_BACK, Phase::Down));

        assert_eq!(edit.erase, 1);
        assert!(edit.insert.is_empty());
        assert!(engine.keys().is_empty());
    }

    #[test]
    fn backspace_after_a_space_repairs_the_committed_word() {
        let mut engine = engine();
        type_keys(&mut engine, "rrk");
        engine.key(KeyEvent::key(VK_SPACE, Phase::Down));

        // The first press takes the space the commit left behind...
        let edit = engine.key(KeyEvent::key(VK_BACK, Phase::Down));
        assert_eq!(edit.erase, 1);
        assert!(edit.insert.is_empty());
        assert_eq!(engine.state().committed, "র\u{09CD}ক");

        // ...and the second finds a reph at the end of the committed word, so the
        // syllable comes off as one and its consonant comes back.
        let edit = engine.key(KeyEvent::key(VK_BACK, Phase::Down));
        assert_eq!(edit.erase, 3);
        assert_eq!(edit.insert, "ক");
        // Nothing came before the syllable, so the tail is the consonant alone.
        assert_eq!(engine.state().committed, "ক");
    }

    #[test]
    fn a_space_commits_the_word_and_belongs_to_the_host() {
        let mut engine = engine();
        type_keys(&mut engine, "k");

        let edit = engine.key(KeyEvent::key(VK_SPACE, Phase::Down));

        assert!(edit.commit, "the composition ends");
        assert!(!edit.swallow, "the host types the space");
        assert!(edit.insert.is_empty());
        assert!(engine.keys().is_empty());
        assert_eq!(engine.state().committed, "ক ");
    }

    #[test]
    fn enter_commits_even_in_ansi_mode() {
        let mut engine = engine();
        engine.set_mode(OutputMode::Ansi);
        type_keys(&mut engine, "k");

        let edit = engine.key(KeyEvent::key(VK_RETURN, Phase::Down));

        assert!(edit.commit);
        assert_eq!(engine.state().committed, "ক ");
    }

    #[test]
    fn caps_lock_is_a_shift_unless_the_setting_says_otherwise() {
        let mut engine = engine();
        // A shell that resolves the character itself sends it in `ch`; a shell
        // that does not sends the virtual key and the modifiers. The phonetic
        // grammar is about the letter, so this is the second kind.
        let mut event = KeyEvent::key(0x4B, Phase::Down);
        event.modifiers = Modifiers {
            caps_lock: true,
            ..Modifiers::default()
        };

        engine.key(event);
        assert_eq!(engine.keys(), "K");

        let forgot = &mut PhoneticEngine::default();
        forgot.set_settings(TypingSettings {
            ignore_caps_lock: true,
            ..TypingSettings::default()
        });
        forgot.key(event);
        assert_eq!(forgot.keys(), "k");
    }

    #[test]
    fn a_query_or_a_release_changes_nothing() {
        let mut engine = engine();
        type_keys(&mut engine, "ko");

        assert_eq!(engine.key(KeyEvent::text('t').test()), Edit::noop());
        assert_eq!(engine.key(KeyEvent::key(0x54, Phase::Up)), Edit::noop());
        assert_eq!(engine.keys(), "ko");
    }

    #[test]
    fn a_shortcut_key_is_passed_on_and_forgets_the_word() {
        let mut engine = engine();
        type_keys(&mut engine, "ko");
        let mut event = KeyEvent::text('c');
        event.modifiers = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };

        let edit = engine.key(event);

        assert_eq!(edit, Edit::noop());
        assert!(engine.keys().is_empty());
        assert!(!edit.swallow, "the host handles the shortcut");
    }

    #[test]
    fn a_caret_key_forgets_the_word_and_is_passed_on() {
        let mut engine = engine();
        type_keys(&mut engine, "ko");

        let edit = engine.key(KeyEvent::key(0x25, Phase::Down));

        assert!(!edit.swallow);
        assert!(engine.keys().is_empty());
    }

    #[test]
    fn an_adopted_preview_is_what_the_next_key_erases() {
        // The shell may show another spelling than the one the keys spell: the
        // row the user moved to in the candidate list. The next keystroke is
        // still a diff against the screen, so it has to erase the adopted word
        // and not the one its own keys would have produced.
        let mut engine = engine();
        type_keys(&mut engine, "ko");
        let own = engine.render(&engine.preview());
        let chosen = "আমি";
        assert_ne!(own, chosen);

        engine.adopt(chosen);
        // The keys still name the word, so a commit after the pick still
        // records it under what the user typed.
        assert_eq!(engine.keys(), "ko");

        // The next edit is measured against the adopted word, not the old one.
        let edit = engine.key(KeyEvent::key(VK_BACK, Phase::Down));
        assert!(edit.erase > 0, "{edit:?}");
        assert!(
            edit.erase <= chosen.encode_utf16().count() as u32,
            "the erase must stay inside the word on screen: {edit:?}"
        );
    }

    #[test]
    fn ansi_mode_types_bijoy_and_erases_its_bytes() {
        let mut engine = engine();
        engine.set_mode(OutputMode::Ansi);
        let edits = type_keys(&mut engine, "k");

        assert_eq!(document(&edits), "K");
        let edit = engine.key(KeyEvent::key(VK_BACK, Phase::Down));
        assert_eq!(edit.erase, 1);
    }

    #[test]
    fn a_key_the_table_does_not_know_passes_through() {
        let mut engine = engine();

        // `VK_T` maps to `t`, which the grammar turns into `ত`: consumed.
        let edit = engine.key(KeyEvent::key(0x54, Phase::Down));
        assert!(edit.swallow);

        // A key with no mapping at all (`0x01`, the oracle's control) passes.
        let edit = engine.key(KeyEvent::key(0x01, Phase::Down));
        assert_eq!(edit, Edit::noop());
        // The host types it, so the word being built is untouched.
        assert_eq!(engine.keys(), "t");
    }

    #[test]
    fn a_typed_word_offers_a_candidate_list() {
        let mut engine = engine();
        type_keys(&mut engine, "bhal");

        let list = engine.suggestion(&crate::SuggestionOptions::default());
        assert_eq!(list.phonetic(), "ভাল");
        assert_eq!(list.selected_text(), Some("ভাল"));

        // A space commits the word and starts the next one, so the list goes
        // with it: there is nothing to suggest until the next key.
        engine.key(KeyEvent::key(VK_SPACE, Phase::Down));
        assert!(
            engine
                .suggestion(&crate::SuggestionOptions::default())
                .is_empty()
        );
    }
}
