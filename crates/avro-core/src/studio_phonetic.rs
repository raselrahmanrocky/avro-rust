//! Translator for phonetic layouts built with prototype-layout-studio.
//!
//! Studio phonetic layouts carry their own ordered rewrite rules. Normal mode
//! lets a later rule win over an earlier overlapping match; single-pass mode
//! protects group-reference rules and combines the rest into one alternation.
//! The `avro_rust` compatibility mode mirrors the built-in Avro escapes.

use avro_layout::StudioPhonetic;
use avro_layout::StudioPhoneticRule;
use fancy_regex::Captures;
use fancy_regex::Regex as FancyRegex;

#[derive(Debug, Clone)]
enum CompiledKind {
    Regex(FancyRegex),
    Literal(String),
}

#[derive(Debug, Clone)]
struct CompiledRule {
    kind: CompiledKind,
    replacement: String,
}

/// A compiled studio phonetic rule set.
#[derive(Debug, Clone)]
pub struct StudioPhoneticTranslator {
    config: StudioPhonetic,
    normal: Vec<CompiledRule>,
    single_ref: Vec<CompiledRule>,
    single_main: Option<FancyRegex>,
    single_values: Vec<String>,
}

impl StudioPhoneticTranslator {
    /// Compiles the rules of a studio phonetic layout.
    #[must_use]
    pub fn new(config: &StudioPhonetic) -> Self {
        let mut translator = Self {
            config: config.clone(),
            normal: Vec::new(),
            single_ref: Vec::new(),
            single_main: None,
            single_values: Vec::new(),
        };
        translator.rebuild();
        translator
    }

    /// Whether `ch` ends a word the way punctuation does in this layout.
    #[must_use]
    pub fn is_non_joiner(&self, ch: char) -> bool {
        self.config
            .non_joiner_chars
            .iter()
            .any(|entry| entry.chars().eq(std::iter::once(ch)))
    }

    /// Translates one word and strips the layout's ignored characters.
    #[must_use]
    pub fn translate(&self, input: &str) -> String {
        let mut output = if self.config.compat.as_deref() == Some("avro_rust") {
            self.translate_avro_rust(input)
        } else if !self.config.single_pass || self.single_main.is_none() {
            self.apply_normal_rules(input)
        } else {
            self.translate_single_pass(input)
        };
        for ignored in &self.config.ignore_chars {
            if !ignored.is_empty() {
                output = output.replace(ignored, "");
            }
        }
        output
    }

    fn rebuild(&mut self) {
        self.normal.clear();
        self.single_ref.clear();
        self.single_main = None;
        self.single_values.clear();

        let mut rest: Vec<&StudioPhoneticRule> = Vec::new();

        for rule in &self.config.rules {
            if !rule.enabled || rule.pattern.is_empty() {
                continue;
            }
            self.normal.push(compile_rule(rule));
            if has_group_ref(&rule.replacement) {
                self.single_ref.push(compile_rule(rule));
            } else {
                rest.push(rule);
            }
        }

        if self.config.single_pass && !rest.is_empty() {
            rest.sort_by(|a, b| {
                b.pattern
                    .chars()
                    .count()
                    .cmp(&a.pattern.chars().count())
                    .then_with(|| a.pattern.cmp(&b.pattern))
            });

            let mut alts = Vec::with_capacity(rest.len());
            let mut values = Vec::with_capacity(rest.len());
            for (group_idx, rule) in rest.iter().enumerate() {
                let pat = if FancyRegex::new(&rule.pattern).is_ok() {
                    rule.pattern.clone()
                } else {
                    regex::escape(&rule.pattern)
                };
                alts.push(format!("(?P<P{group_idx}>{pat})"));
                values.push(rule.replacement.replace("$$", "$"));
            }

            let combined = alts.join("|");
            if let Ok(re) = FancyRegex::new(&combined) {
                self.single_main = Some(re);
                self.single_values = values;
            }
        }
    }

    fn translate_single_pass(&self, input: &str) -> String {
        let mut segments = vec![(input.to_string(), false)];
        for rule in &self.single_ref {
            let mut next_segments = Vec::new();
            for (segment_text, protected) in segments {
                if protected {
                    next_segments.push((segment_text, true));
                    continue;
                }
                match &rule.kind {
                    CompiledKind::Regex(re) => {
                        next_segments.extend(apply_protected(re, &segment_text, &rule.replacement));
                    }
                    CompiledKind::Literal(key) => {
                        if segment_text.contains(key.as_str()) {
                            let replaced = segment_text.replace(key.as_str(), &rule.replacement);
                            next_segments.push((replaced, true));
                        } else {
                            next_segments.push((segment_text, false));
                        }
                    }
                }
            }
            segments = next_segments;
        }

        let Some(re) = self.single_main.as_ref() else {
            return segments.into_iter().map(|(segment, _)| segment).collect();
        };
        let values = &self.single_values;
        let mut output = String::new();
        for (segment_text, protected) in segments {
            if protected {
                output.push_str(&segment_text);
                continue;
            }
            let replaced = match re.try_replacen(&segment_text, 0, |caps: &Captures<'_, str>| {
                for (idx, value) in values.iter().enumerate() {
                    if caps.name(&format!("P{idx}")).is_some() {
                        return value.clone();
                    }
                }
                caps.get(0)
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_default()
            }) {
                Ok(out) => out.into_owned(),
                Err(_) => segment_text,
            };
            output.push_str(&replaced);
        }
        output
    }

    fn apply_normal_rules(&self, input: &str) -> String {
        let mut text = input.to_string();
        for (idx, rule) in self.normal.iter().enumerate() {
            let later = &self.normal[idx + 1..];
            text = match &rule.kind {
                CompiledKind::Regex(re) => {
                    apply_one_with_later(re, &text, &rule.replacement, later)
                }
                CompiledKind::Literal(key) => {
                    apply_literal_with_later(key, &text, &rule.replacement, later)
                }
            };
        }
        text
    }

    fn translate_avro_rust(&self, input: &str) -> String {
        if !input
            .chars()
            .all(|ch| ch.is_ascii() || matches!(ch, '\u{200C}' | '\u{200D}'))
        {
            return input.to_owned();
        }
        self.translate_avro_escaped(input)
    }

    fn translate_avro_escaped(&self, input: &str) -> String {
        let Some(position) = input.find('\\') else {
            return self.translate_avro_plain(input);
        };
        let run = input[position..]
            .bytes()
            .take_while(|byte| *byte == b'\\')
            .count();
        let left = &input[..position];
        let right = &input[position + run..];
        let (mut output, slashes) = match run {
            1 => (self.translate_avro_plain(left), 1),
            2 => (left.to_owned(), 0),
            n if n % 2 == 1 => (left.to_owned(), (n - 1) / 2),
            n => (self.translate_avro_plain(left), n / 2),
        };
        output.push_str(&"\\".repeat(slashes));
        output.push_str(&self.translate_avro_escaped(right));
        output
    }

    fn translate_avro_plain(&self, input: &str) -> String {
        let mut output = self.translate_avro_special_sequences(input);
        apply_canonical_ya_rules(input, &mut output);
        output
    }

    fn translate_avro_special_sequences(&self, input: &str) -> String {
        const HASANTA: &str = "\u{09CD}";
        const ZWNJ: &str = "\u{200C}";
        const ZWJ: &str = "\u{200D}";
        const VISARGA: &str = "\u{0983}";
        const KHANDA_TA: &str = "\u{09CE}";
        const CHANDRABINDU: &str = "\u{0981}";
        const NUKTA: &str = "\u{09BC}";
        const BENGALI_KA: &str = "\u{0995}";

        let bytes = input.as_bytes();
        let mut output = String::with_capacity(input.len() * 3);
        let mut ordinary = String::new();
        let mut after_hasanta = false;
        let mut after_km = false;
        let mut index = 0;

        while index < bytes.len() {
            if bytes[index] == b',' {
                let special = if bytes[index..].starts_with(b",..") {
                    Some((3, HASANTA, ZWJ))
                } else if bytes[index..].starts_with(b",.") {
                    Some((2, HASANTA, ZWNJ))
                } else if bytes[index..].starts_with(b",,") {
                    Some((2, HASANTA, ""))
                } else {
                    None
                };
                if let Some((length, hasanta, joiner)) = special {
                    self.flush_avro_ordinary(&mut output, &mut ordinary, after_hasanta, after_km);
                    output.push_str(hasanta);
                    after_km = false;
                    output.push_str(joiner);
                    after_hasanta = true;
                    index += length;
                    continue;
                }
            }

            if bytes[index] == b':' {
                let run_end = bytes[index..]
                    .iter()
                    .position(|byte| *byte != b':')
                    .map_or(bytes.len(), |offset| index + offset);
                let count = run_end - index;

                let mut backtick = run_end;
                let joiner_length = if input[backtick..].starts_with('\u{200C}')
                    || input[backtick..].starts_with('\u{200D}')
                {
                    3
                } else {
                    0
                };
                if joiner_length != 0 {
                    backtick += joiner_length;
                }

                self.flush_avro_ordinary(&mut output, &mut ordinary, after_hasanta, after_km);
                after_hasanta = false;
                after_km = false;
                if bytes.get(backtick) == Some(&b'`') {
                    for _ in 1..count {
                        output.push_str(VISARGA);
                    }
                    output.push(':');
                    index = backtick + 1;
                } else {
                    for _ in 0..count {
                        output.push_str(VISARGA);
                    }
                    index = run_end;
                }
                continue;
            }

            if bytes[index..].starts_with(b"t``") {
                self.emit_avro_token(
                    &mut output,
                    &mut ordinary,
                    &mut after_hasanta,
                    &mut after_km,
                    KHANDA_TA,
                );
                index += 3;
                continue;
            }

            if bytes[index..].starts_with(b"TH") {
                self.emit_avro_token(
                    &mut output,
                    &mut ordinary,
                    &mut after_hasanta,
                    &mut after_km,
                    KHANDA_TA,
                );
                index += 2;
                continue;
            }

            if bytes[index] == b'X' {
                self.emit_avro_token(
                    &mut output,
                    &mut ordinary,
                    &mut after_hasanta,
                    &mut after_km,
                    KHANDA_TA,
                );
                index += 1;
                continue;
            }

            if bytes[index..].starts_with(b"xx") {
                self.emit_avro_token(
                    &mut output,
                    &mut ordinary,
                    &mut after_hasanta,
                    &mut after_km,
                    CHANDRABINDU,
                );
                index += 2;
                continue;
            }

            if bytes[index..].starts_with(b"./") {
                self.emit_avro_token(
                    &mut output,
                    &mut ordinary,
                    &mut after_hasanta,
                    &mut after_km,
                    NUKTA,
                );
                index += 2;
                continue;
            }

            let km_consumed = ordinary
                .as_bytes()
                .last()
                .is_some_and(|byte| matches!(*byte, b'k' | b'l' | b'n' | b's'));
            if !km_consumed && bytes[index..].starts_with(b"km") {
                self.flush_avro_ordinary(&mut output, &mut ordinary, after_hasanta, after_km);
                output.push_str(BENGALI_KA);
                output.push_str(HASANTA);
                after_hasanta = true;
                after_km = true;
                index += 1;
                continue;
            }

            if bytes[index..].starts_with(b"``") {
                self.emit_avro_token(
                    &mut output,
                    &mut ordinary,
                    &mut after_hasanta,
                    &mut after_km,
                    "`",
                );
                index += 2;
                continue;
            }

            let width = avro_utf8_width(bytes[index]);
            ordinary.push_str(&input[index..index + width]);
            index += width;
        }

        self.flush_avro_ordinary(&mut output, &mut ordinary, after_hasanta, after_km);
        output
    }

    fn flush_avro_ordinary(
        &self,
        output: &mut String,
        ordinary: &mut String,
        after_hasanta: bool,
        after_km: bool,
    ) {
        if ordinary.is_empty() {
            return;
        }
        if ordinary.is_ascii() {
            if after_km {
                self.flush_avro_after_km(output, ordinary);
                return;
            }
            if after_hasanta {
                if let Some((vowel, rest)) = leading_dependent_vowel(ordinary) {
                    if vowel != 0 {
                        let sign = char::from_u32(vowel)
                            .expect("a Borno vowel sign is a Unicode scalar value");
                        output.push(sign);
                    }
                    if !rest.is_empty() {
                        output.push_str(&self.apply_normal_rules(rest));
                    }
                    ordinary.clear();
                    return;
                }
            }
            output.push_str(&self.apply_normal_rules(ordinary));
        } else {
            output.push_str(ordinary);
        }
        ordinary.clear();
    }

    fn flush_avro_after_km(&self, output: &mut String, ordinary: &mut String) {
        debug_assert!(ordinary.starts_with('m'));
        let converted = self.apply_normal_rules(ordinary);
        let next = ordinary.as_bytes().get(1).copied();
        let keep_hasanta = matches!(next, Some(b'w' | b'r' | b'y' | b'z' | b'Y' | b'Z'));

        if keep_hasanta {
            output.push_str(&converted);
        } else if let Some(after_m) = converted.strip_prefix('ম') {
            if let Some(after_hasanta) = after_m.strip_prefix('\u{09CD}') {
                output.push('ম');
                output.push_str(after_hasanta);
            } else {
                output.push_str(&converted);
            }
        } else {
            output.push_str(&converted);
        }
        ordinary.clear();
    }

    fn emit_avro_token(
        &self,
        output: &mut String,
        ordinary: &mut String,
        after_hasanta: &mut bool,
        after_km: &mut bool,
        text: &str,
    ) {
        self.flush_avro_ordinary(output, ordinary, *after_hasanta, *after_km);
        output.push_str(text);
        *after_hasanta = false;
        *after_km = false;
    }
}

fn has_group_ref(rep: &str) -> bool {
    let bytes = rep.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'$' {
            if bytes[i + 1] == b'$' {
                i += 2;
                continue;
            }
            if bytes[i + 1].is_ascii_digit() && bytes[i + 1] != b'0' {
                return true;
            }
            if bytes[i + 1] == b'{' {
                let rest = &rep[i + 2..];
                if rest.starts_with(|c: char| c.is_ascii_digit() && c != '0') {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

fn expand_replacement(template: &str, caps: &Captures<'_, str>) -> String {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '$' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            Some('$') => {
                chars.next();
                out.push('$');
            }
            Some('{') => {
                let mut probe = chars.clone();
                probe.next();
                let mut digits = String::new();
                while let Some(&d) = probe.peek() {
                    if d.is_ascii_digit() {
                        digits.push(d);
                        probe.next();
                    } else {
                        break;
                    }
                }
                if !digits.is_empty() && probe.peek() == Some(&'}') {
                    probe.next();
                    chars = probe;
                    if let Ok(idx) = digits.parse::<usize>() {
                        if let Some(m) = caps.get(idx) {
                            out.push_str(m.as_str());
                        }
                    }
                } else {
                    out.push('$');
                }
            }
            Some(d) if d.is_ascii_digit() => {
                let mut digits = String::new();
                while let Some(&next) = chars.peek() {
                    if next.is_ascii_digit() {
                        digits.push(next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                if let Ok(idx) = digits.parse::<usize>() {
                    if let Some(m) = caps.get(idx) {
                        out.push_str(m.as_str());
                    }
                }
            }
            _ => out.push('$'),
        }
    }
    out
}

fn apply_one(re: &FancyRegex, text: &str, replacement: &str) -> String {
    match re.try_replacen(text, 0, |caps: &Captures<'_, str>| {
        expand_replacement(replacement, caps)
    }) {
        Ok(out) => out.into_owned(),
        Err(_) => text.replace(re.as_str(), replacement),
    }
}

fn overlaps(start: usize, end: usize, other_start: usize, other_end: usize) -> bool {
    if start == end {
        other_start <= start && other_end > start
    } else {
        other_start < end && other_end > start
    }
}

fn later_rule_dominates(
    text: &str,
    start: usize,
    end: usize,
    match_len: usize,
    later: &[CompiledRule],
) -> bool {
    for rule in later {
        match &rule.kind {
            CompiledKind::Literal(key) => {
                if key.is_empty() || key.chars().count() <= match_len {
                    continue;
                }
                for (pos, _) in text.char_indices() {
                    if text[pos..].starts_with(key.as_str()) {
                        let other_end = pos + key.len();
                        if overlaps(start, end, pos, other_end) {
                            return true;
                        }
                    }
                }
            }
            CompiledKind::Regex(re) => {
                for item in re.captures_iter(text) {
                    let Ok(caps) = item else { break };
                    let Some(other) = caps.get(0) else { continue };
                    if other.as_str().chars().count() > match_len
                        && overlaps(start, end, other.start(), other.end())
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn apply_one_with_later(
    re: &FancyRegex,
    text: &str,
    replacement: &str,
    later: &[CompiledRule],
) -> String {
    if later.is_empty() {
        return apply_one(re, text, replacement);
    }
    match re.try_replacen(text, 0, |caps: &Captures<'_, str>| {
        let Some(matched) = caps.get(0) else {
            return String::new();
        };
        if later_rule_dominates(
            text,
            matched.start(),
            matched.end(),
            matched.as_str().chars().count(),
            later,
        ) {
            return matched.as_str().to_string();
        }
        expand_replacement(replacement, caps)
    }) {
        Ok(out) => out.into_owned(),
        Err(_) => text.replace(re.as_str(), replacement),
    }
}

fn apply_literal_with_later(
    key: &str,
    text: &str,
    replacement: &str,
    later: &[CompiledRule],
) -> String {
    if key.is_empty() {
        return text.to_string();
    }
    if later.is_empty() {
        return text.replace(key, replacement);
    }
    let key_len = key.chars().count();
    let mut out = String::with_capacity(text.len());
    let mut last_end = 0usize;
    for (start, matched) in text.match_indices(key) {
        let end = start + matched.len();
        if start < last_end {
            continue;
        }
        out.push_str(&text[last_end..start]);
        if later_rule_dominates(text, start, end, key_len, later) {
            out.push_str(matched);
        } else {
            out.push_str(replacement);
        }
        last_end = end;
    }
    out.push_str(&text[last_end..]);
    out
}

fn push_segment(segments: &mut Vec<(String, bool)>, text: &str, protected: bool) {
    if text.is_empty() {
        return;
    }
    if let Some((last_text, last_protected)) = segments.last_mut() {
        if *last_protected == protected {
            last_text.push_str(text);
            return;
        }
    }
    segments.push((text.to_string(), protected));
}

fn apply_protected(re: &FancyRegex, text: &str, replacement: &str) -> Vec<(String, bool)> {
    let mut segments = Vec::new();
    let mut last_end = 0usize;
    for item in re.captures_iter(text) {
        let caps = match item {
            Ok(caps) => caps,
            Err(_) => break,
        };
        let Some(matched) = caps.get(0) else {
            continue;
        };
        let (start, end) = (matched.start(), matched.end());
        if start < last_end {
            continue;
        }
        if start > last_end {
            push_segment(&mut segments, &text[last_end..start], false);
        }
        let expanded = expand_replacement(replacement, &caps);
        push_segment(&mut segments, &expanded, true);
        last_end = end;
    }
    if last_end < text.len() {
        push_segment(&mut segments, &text[last_end..], false);
    }
    if segments.is_empty() {
        push_segment(&mut segments, text, false);
    }
    segments
}

fn compile_rule(rule: &StudioPhoneticRule) -> CompiledRule {
    match FancyRegex::new(&rule.pattern) {
        Ok(re) => CompiledRule {
            kind: CompiledKind::Regex(re),
            replacement: rule.replacement.clone(),
        },
        Err(_) => CompiledRule {
            kind: CompiledKind::Literal(rule.pattern.clone()),
            replacement: rule.replacement.clone(),
        },
    }
}

fn leading_dependent_vowel(ordinary: &str) -> Option<(u32, &str)> {
    const SIGNS: [(&str, u32); 12] = [
        ("OI", 0x09C8),
        ("OU", 0x09CC),
        ("a", 0x09BE),
        ("A", 0x09BE),
        ("i", 0x09BF),
        ("I", 0x09C0),
        ("u", 0x09C1),
        ("U", 0x09C2),
        ("e", 0x09C7),
        ("E", 0x09C7),
        ("o", 0),
        ("O", 0x09CB),
    ];
    SIGNS
        .iter()
        .find_map(|(key, sign)| ordinary.strip_prefix(key).map(|rest| (*sign, rest)))
}

fn avro_utf8_width(first: u8) -> usize {
    if first.is_ascii() { 1 } else { 3 }
}

fn apply_canonical_ya_rules(input: &str, output: &mut String) {
    const BENGALI_INDEPENDENT_I: &str = "\u{0987}";
    const BENGALI_YA_PHALA: &str = "\u{09DF}";
    if input.starts_with("yZ") {
        if let Some(rest) = output
            .strip_prefix(BENGALI_INDEPENDENT_I)
            .and_then(|rest| rest.strip_prefix(BENGALI_YA_PHALA))
        {
            *output = rest.to_owned();
        }
    } else if input.starts_with('y') {
        if let Some(rest) = output.strip_prefix(BENGALI_INDEPENDENT_I) {
            *output = rest.to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(pattern: &str, replacement: &str) -> StudioPhoneticRule {
        StudioPhoneticRule {
            pattern: pattern.to_owned(),
            replacement: replacement.to_owned(),
            comment: String::new(),
            enabled: true,
        }
    }

    #[test]
    fn studio_rules_translate_in_order() {
        let config = StudioPhonetic {
            rules: vec![rule("k", "ক"), rule("kh", "খ")],
            ..StudioPhonetic::default()
        };
        let translator = StudioPhoneticTranslator::new(&config);
        assert_eq!(translator.translate("kh"), "খ");
    }

    #[test]
    fn avro_rust_compat_handles_escaped_colons() {
        let config = StudioPhonetic {
            compat: Some("avro_rust".to_owned()),
            rules: vec![rule(":", "ঃ")],
            ..StudioPhonetic::default()
        };
        let translator = StudioPhoneticTranslator::new(&config);
        assert_eq!(translator.translate(":`"), ":");
        assert_eq!(translator.translate("::"), "ঃঃ");
    }
}

#[cfg(test)]
mod studio_preset_tests {
    use crate::dispatch::KeyboardMode;
    use crate::{KeyEvent, Session};

    fn layout(fixture: &str) -> crate::layout::Layout {
        let document = match fixture {
            "official" => {
                include_str!("../../../tests/fixtures/studio/avro-phonetic-official.json")
            }
            "kontho" => include_str!("../../../tests/fixtures/studio/avro-phonetic-kontho.json"),
            other => panic!("unknown studio phonetic fixture {other}"),
        };
        crate::layout::load_json(document.as_bytes()).expect("studio phonetic layout parses")
    }

    fn bangla_session(fixture: &str) -> Session {
        let mut session = Session::new(layout(fixture)).expect("studio phonetic layout opens");
        session.set_keyboard_mode(KeyboardMode::Bangla);
        session
    }

    fn type_word(session: &mut Session, keys: &str) -> String {
        session.reset();
        let mut document = String::new();
        for ch in keys.chars() {
            let edit = session.key(KeyEvent::text(ch));
            let units: Vec<u16> = document.encode_utf16().collect();
            let keep = units.len().saturating_sub(edit.erase as usize);
            let mut text = String::from_utf16(&units[..keep]).expect("valid prefix");
            text.push_str(&edit.insert);
            document = text;
        }
        document
    }

    #[test]
    fn the_kontho_preset_translates_through_a_session() {
        let mut session = bangla_session("kontho");
        for (keys, expected) in [
            ("amar", "\u{0986}\u{09AE}\u{09BE}\u{09B0}"),
            ("kemon", "\u{0995}\u{09C7}\u{09AE}\u{09A8}"),
            (
                "bangla",
                "\u{09AC}\u{09BE}\u{09A8}\u{0997}\u{09CD}\u{09B2}\u{09BE}",
            ),
            ("kri", "\u{0995}\u{09CD}\u{09B0}\u{09BF}"),
            ("gy", "\u{0997}\u{09CD}\u{09AF}"),
            ("sh", "\u{09B6}"),
            ("kh", "\u{0996}"),
            ("a", "\u{0986}"),
            ("OI", "\u{0990}"),
            ("t``", "\u{09CE}"),
            ("X", "\u{0995}\u{09CD}\u{09B8}"),
            ("y", "\u{09DF}"),
        ] {
            assert_eq!(type_word(&mut session, keys), expected, "{keys}");
        }
    }

    #[test]
    fn the_official_preset_translates_through_a_session() {
        let mut session = bangla_session("official");
        for (keys, expected) in [
            ("amar", "\u{0986}\u{09AE}\u{09BE}\u{09B0}"),
            ("kemon", "\u{0995}\u{09C7}\u{09AE}\u{09A8}"),
            ("bangla", "\u{09AC}\u{09BE}\u{0982}\u{09B2}\u{09BE}"),
            ("kri", "\u{0995}\u{09CD}\u{09B0}\u{09BF}"),
            ("gy", "\u{0997}\u{09CD}\u{09AF}"),
            ("sh", "\u{09B6}"),
            ("kh", "\u{0996}"),
            ("a", "\u{0986}"),
            ("OI", "\u{0990}"),
            ("t``", "\u{09CE}"),
            ("X", "\u{09CE}"),
            ("y", "\u{09DF}"),
            (":`", ":"),
            ("::", "\u{0983}\u{0983}"),
        ] {
            assert_eq!(type_word(&mut session, keys), expected, "{keys}");
        }
    }

    #[test]
    fn a_studio_phonetic_session_offers_phonetic_candidates() {
        let mut session = bangla_session("kontho");
        assert!(session.is_phonetic());
        session.reset();
        for ch in "amar".chars() {
            session.key(KeyEvent::text(ch));
        }
        assert_eq!(
            session.preview().as_deref(),
            Some("\u{0986}\u{09AE}\u{09BE}\u{09B0}")
        );
        let options = crate::SuggestionOptions {
            include_english: true,
            ..crate::SuggestionOptions::default()
        };
        let list = session
            .suggestion(&options)
            .expect("phonetic candidate list");
        assert_eq!(list.phonetic(), "\u{0986}\u{09AE}\u{09BE}\u{09B0}");
        assert_eq!(
            list.candidates()[0].text(),
            "\u{0986}\u{09AE}\u{09BE}\u{09B0}"
        );
        assert!(
            list.candidates()
                .iter()
                .any(|candidate| candidate.text() == "amar")
        );
    }
}
