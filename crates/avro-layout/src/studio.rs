//! Reader for layout documents built with prototype-layout-studio.
//!
//! Studio documents are JSON with `schema_version` (1 fixed, 2 fixed or
//! phonetic) instead of the legacy `schema`/`version` header. The legacy key
//! names are mapped onto the same virtual-key table the engine already uses,
//! while the studio metadata (link key, trigger keys, sequences and phonetic
//! rules) is kept on the [`Layout`] so the engine can honour it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::keymap::{self, Suffix};
use crate::{Layout, LayoutError, LayoutId, StudioEngine, TypingStyle};

/// Per-key output layers in a studio layout.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StudioKeyMapping {
    /// Unshifted layer.
    pub normal: String,
    /// Shift layer.
    pub shift: String,
    /// AltGr / link layer.
    pub altgr: String,
    /// Shift+AltGr / link-shift layer.
    pub shift_altgr: String,
    /// Link layer (mirrors `altgr` after normalization).
    pub link_normal: String,
    /// Link-shift layer (mirrors `shift_altgr` after normalization).
    pub link_shift: String,
}

impl StudioKeyMapping {
    /// The value for one layer.
    #[must_use]
    pub fn get(&self, layer: StudioKeyLayer) -> &str {
        match layer {
            StudioKeyLayer::Normal => &self.normal,
            StudioKeyLayer::Shift => &self.shift,
            StudioKeyLayer::AltGr => &self.altgr,
            StudioKeyLayer::ShiftAltGr => &self.shift_altgr,
        }
    }
}

/// One of the four output layers a key carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StudioKeyLayer {
    /// Unshifted.
    Normal,
    /// Shift.
    Shift,
    /// AltGr / link.
    AltGr,
    /// Shift+AltGr / link-shift.
    ShiftAltGr,
}

/// The link-key and orthographic switches of a studio fixed layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StudioBehaviors {
    /// The link key's studio key name (for example `KeyG`).
    pub link_key: String,
    /// Move pre-base vowels around conjuncts.
    pub pre_base_vowel_reordering: bool,
    /// Compose ে+া into ো and ে+ৗ into ৌ.
    pub compound_vowels: bool,
    /// Compose অ+া into আ.
    pub vowel_composition: bool,
    /// Reph placement rule.
    pub reph_rule: bool,
    /// Chandrabindu follows a vowel sign.
    pub chandrabindu_fix: bool,
}

impl Default for StudioBehaviors {
    fn default() -> Self {
        Self {
            link_key: "KeyG".to_owned(),
            pre_base_vowel_reordering: true,
            compound_vowels: true,
            vowel_composition: true,
            reph_rule: true,
            chandrabindu_fix: true,
        }
    }
}

/// Studio key names that produce vowels, reph and hasanta when unmapped.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StudioTriggerKeys {
    /// ে
    pub e_kaar: String,
    /// ি
    pub i_kaar: String,
    /// ৈ
    pub oi_kaar: String,
    /// া
    pub aa_kaar: String,
    /// ৌ
    pub au_kaar: String,
    /// র্
    pub reph: String,
    /// ্
    pub hasanta: String,
}

/// One studio key sequence or regex output rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StudioSequence {
    /// Literal stroke tokens for a non-regex sequence.
    pub keys: Vec<String>,
    /// Pattern for a regex rule.
    pub pattern: String,
    /// Whether the rule is a regex.
    pub is_regex: bool,
    /// Replacement output.
    pub output: String,
    /// Author's comment.
    pub comment: String,
    /// Whether the rule is active.
    pub enabled: bool,
}

/// One studio phonetic rewrite rule.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StudioPhoneticRule {
    /// Pattern to match.
    pub pattern: String,
    /// Replacement text.
    pub replacement: String,
    /// Author's comment.
    pub comment: String,
    /// Whether the rule is active.
    pub enabled: bool,
}

/// Phonetic engine configuration and rules.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StudioPhonetic {
    /// Apply rules in a single combined pass.
    pub single_pass: bool,
    /// Macro translation switch.
    pub macro_translate: bool,
    /// Characters stripped from input.
    pub ignore_chars: Vec<String>,
    /// Characters that end a word.
    pub non_joiner_chars: Vec<String>,
    /// Blocked key names.
    pub blocked_keys: Vec<String>,
    /// Dictionary id.
    pub dictionary_id: String,
    /// Reverse map id.
    pub reverse_map_id: String,
    /// Compatibility mode (`avro_rust` delegates to the built-in translator).
    pub compat: Option<String>,
    /// Rewrite rules in order.
    pub rules: Vec<StudioPhoneticRule>,
}

/// Everything a studio document contributes beyond the key table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioLayout {
    /// The studio schema version.
    pub schema_version: u32,
    /// Fixed or phonetic engine.
    pub engine: StudioEngine,
    /// Studio metadata id.
    pub meta_id: String,
    /// Studio metadata display name.
    pub meta_name: String,
    /// Studio metadata version.
    pub meta_version: String,
    /// Studio metadata developer.
    pub meta_developer: String,
    /// Studio metadata comment.
    pub meta_comment: String,
    /// Fixed-layout switches.
    pub behaviors: StudioBehaviors,
    /// Trigger keys.
    pub trigger_keys: StudioTriggerKeys,
    /// Per-key layers, keyed by studio key name.
    pub keymap: BTreeMap<String, StudioKeyMapping>,
    /// Sequences and regex rules.
    pub sequences: Vec<StudioSequence>,
    /// Phonetic configuration.
    pub phonetic: StudioPhonetic,
}

impl Default for StudioLayout {
    fn default() -> Self {
        Self {
            schema_version: 2,
            engine: StudioEngine::Fixed,
            meta_id: String::new(),
            meta_name: String::new(),
            meta_version: String::new(),
            meta_developer: String::new(),
            meta_comment: String::new(),
            behaviors: StudioBehaviors::default(),
            trigger_keys: StudioTriggerKeys::default(),
            keymap: BTreeMap::new(),
            sequences: Vec::new(),
            phonetic: StudioPhonetic::default(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
struct Document {
    schema_version: u32,
    engine: StudioEngine,
    meta: Meta,
    behaviors: StudioBehaviors,
    trigger_keys: StudioTriggerKeys,
    keymap: BTreeMap<String, StudioKeyMapping>,
    sequences: Vec<StudioSequence>,
    phonetic: StudioPhonetic,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            schema_version: 2,
            engine: StudioEngine::Fixed,
            meta: Meta::default(),
            behaviors: StudioBehaviors::default(),
            trigger_keys: StudioTriggerKeys::default(),
            keymap: BTreeMap::new(),
            sequences: Vec::new(),
            phonetic: StudioPhonetic::default(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Meta {
    id: String,
    name: String,
    version: String,
    developer: String,
    comment: String,
}

/// Whether a JSON document is a studio layout rather than a legacy one.
#[must_use]
pub fn is_studio_document(document: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(document)
        .ok()
        .and_then(|value| value.as_object().cloned())
        .is_some_and(|object| object.contains_key("schema_version") || object.contains_key("meta"))
}

/// Reads a studio layout document into a [`Layout`].
pub fn load(document: &[u8]) -> Result<Layout, LayoutError> {
    let mut doc: Document = serde_json::from_slice(document)
        .map_err(|error| LayoutError::InvalidSchema(format!("JSON: {error}")))?;
    if doc.schema_version < 2 {
        doc.engine = StudioEngine::Fixed;
        doc.phonetic = StudioPhonetic::default();
    }
    if doc.engine == StudioEngine::Fixed {
        for mapping in doc.keymap.values_mut() {
            if mapping.altgr.is_empty() && !mapping.link_normal.is_empty() {
                mapping.altgr = mapping.link_normal.clone();
            }
            if mapping.shift_altgr.is_empty() && !mapping.link_shift.is_empty() {
                mapping.shift_altgr = mapping.link_shift.clone();
            }
            mapping.link_normal = mapping.altgr.clone();
            mapping.link_shift = mapping.shift_altgr.clone();
        }
    }
    if doc.meta.id.trim().is_empty() {
        return Err(LayoutError::InvalidSchema(
            "meta.id: must not be empty".to_owned(),
        ));
    }
    let id = doc.meta.id.clone();
    let name = if doc.meta.name.trim().is_empty() {
        id.clone()
    } else {
        doc.meta.name.clone()
    };
    let mut keys = BTreeMap::new();
    for (key_name, mapping) in &doc.keymap {
        let Some(vk) = studio_vk(key_name) else {
            continue;
        };
        for (suffix, value) in [
            (Suffix::Normal, &mapping.normal),
            (Suffix::Shift, &mapping.shift),
            (Suffix::AltGr, &mapping.altgr),
            (Suffix::ShiftAltGr, &mapping.shift_altgr),
        ] {
            if !value.is_empty() {
                keys.insert((vk, suffix), value.clone());
            }
        }
    }
    let studio = StudioLayout {
        schema_version: doc.schema_version,
        engine: doc.engine,
        meta_id: doc.meta.id,
        meta_name: doc.meta.name,
        meta_version: doc.meta.version,
        meta_developer: doc.meta.developer,
        meta_comment: doc.meta.comment,
        behaviors: doc.behaviors,
        trigger_keys: doc.trigger_keys,
        keymap: doc.keymap,
        sequences: doc.sequences,
        phonetic: doc.phonetic,
    };
    Ok(Layout {
        id: LayoutId::new(id),
        name,
        styles: vec![TypingStyle::Modern, TypingStyle::Old],
        keys,
        studio: Some(studio),
    })
}

/// Maps a studio key name (`KeyA`, `Digit1`, `Slash`, …) to a Win32 VK code.
#[must_use]
pub fn studio_vk(name: &str) -> Option<u32> {
    use keymap::vk;
    let letter = name.strip_prefix("Key").and_then(|rest| {
        let mut chars = rest.chars();
        let ch = chars.next()?;
        (chars.next().is_none() && ch.is_ascii_uppercase())
            .then(|| vk::LETTER_A + (ch as u32 - 'A' as u32))
    });
    if let Some(code) = letter {
        return Some(code);
    }
    let digit = name.strip_prefix("Digit").and_then(|rest| {
        let mut chars = rest.chars();
        let ch = chars.next()?;
        (chars.next().is_none() && ch.is_ascii_digit())
            .then(|| vk::DIGIT_0 + (ch as u32 - '0' as u32))
    });
    if let Some(code) = digit {
        return Some(code);
    }
    let code = match name {
        "Backquote" => vk::OEM_3,
        "Minus" => vk::OEM_MINUS,
        "Equal" => vk::OEM_PLUS,
        "BracketLeft" => vk::OEM_4,
        "BracketRight" => vk::OEM_6,
        "Backslash" => vk::OEM_5,
        "Semicolon" => vk::OEM_1,
        "Quote" => vk::OEM_7,
        "Comma" => vk::OEM_COMMA,
        "Period" => vk::OEM_PERIOD,
        "Slash" => vk::OEM_2,
        _ => return None,
    };
    Some(code)
}

/// Maps a Win32 VK code back to its studio key name.
#[must_use]
pub fn studio_key_name(vk_code: u32) -> Option<String> {
    use keymap::vk;
    if (vk::LETTER_A..=vk::LETTER_Z).contains(&vk_code) {
        let ch = char::from_u32('A' as u32 + (vk_code - vk::LETTER_A))?;
        return Some(format!("Key{ch}"));
    }
    if (vk::DIGIT_0..=vk::DIGIT_9).contains(&vk_code) {
        return Some(format!("Digit{}", vk_code - vk::DIGIT_0));
    }
    let name = match vk_code {
        vk::OEM_3 => "Backquote",
        vk::OEM_MINUS => "Minus",
        vk::OEM_PLUS => "Equal",
        vk::OEM_4 => "BracketLeft",
        vk::OEM_6 => "BracketRight",
        vk::OEM_5 => "Backslash",
        vk::OEM_1 => "Semicolon",
        vk::OEM_7 => "Quote",
        vk::OEM_COMMA => "Comma",
        vk::OEM_PERIOD => "Period",
        vk::OEM_2 => "Slash",
        _ => return None,
    };
    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixed_studio_document_loads_its_keys_and_behaviors() {
        let json = br#"{
            "schema_version": 1,
            "meta": {"id": "demo-fixed", "name": "Demo Fixed", "version": "1.0", "developer": "", "comment": ""},
            "behaviors": {"link_key": "KeyG"},
            "trigger_keys": {"e_kaar": "KeyC"},
            "keymap": {
                "KeyA": {"normal": "\u09C3", "shift": "\u09B0\u09CD", "altgr": "\u098B", "shift_altgr": ""},
                "Slash": {"normal": "/", "shift": "?"}
            },
            "sequences": [{"keys": ["KeyJ", "KeyG"], "output": "\u0995\u09CD\u09B7", "enabled": true}]
        }"#;
        let layout = load(json).expect("studio layout loads");
        assert_eq!(layout.id.as_str(), "demo-fixed");
        assert_eq!(layout.name, "Demo Fixed");
        let studio = layout.studio.as_ref().expect("studio metadata");
        assert_eq!(studio.engine, StudioEngine::Fixed);
        assert_eq!(studio.behaviors.link_key, "KeyG");
        assert_eq!(studio.keymap["KeyA"].altgr, "ঋ");
        assert_eq!(studio.keymap["KeyA"].link_normal, "ঋ");
        assert_eq!(studio.sequences.len(), 1);
        assert_eq!(
            layout.character_for(keymap::vk::LETTER_A, keymap::KeyState::plain()),
            Some("\u{09C3}"),
        );
    }

    #[test]
    fn a_phonetic_studio_document_is_recognized() {
        let json = br#"{
            "schema_version": 2,
            "engine": "phonetic",
            "meta": {"id": "demo-phonetic", "name": "Demo Phonetic", "version": "1.0", "developer": "", "comment": ""},
            "phonetic": {"compat": "avro_rust", "rules": [{"pattern": "k", "replacement": "\u0995", "enabled": true}]}
        }"#;
        let layout = load(json).expect("studio layout loads");
        let studio = layout.studio.as_ref().expect("studio metadata");
        assert_eq!(studio.engine, StudioEngine::Phonetic);
        assert_eq!(studio.phonetic.rules.len(), 1);
        assert_eq!(studio.phonetic.compat.as_deref(), Some("avro_rust"));
    }
}
