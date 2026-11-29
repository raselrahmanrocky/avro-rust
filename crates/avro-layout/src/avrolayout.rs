//! The `.avrolayout` reader (work package 1.2).
//!
//! Ported from `LoadLayout` in `KeyboardLayoutLoader.pas`. A layout file is
//! XML whose `<KeyData>` element holds one child per key entry:
//!
//! ```xml
//! <Layout>
//!   <AvroKeyboardVersion>5</AvroKeyboardVersion>
//!   <LayoutName><![CDATA[National (Jatiya)]]></LayoutName>
//!   <KeyData>
//!     <Key_A_Normal><![CDATA[ৃ]]></Key_A_Normal>
//!   </KeyData>
//! </Layout>
//! ```
//!
//! Three behaviours of the Pascal loader are reproduced:
//!
//! 1. **The version is a hard gate.** Anything other than `5` makes Delphi run
//!    the skin converter first; if the file is still not version 5 it refuses
//!    to load. There is no converter here yet, so a non-5 file is an error
//!    rather than a silent half-load.
//! 2. **A key entry with no CDATA is the empty string**, not a missing key.
//!    An entry that clears a key is different from a key that never existed.
//! 3. **The value is HTML-unescaped** (`TNetEncoding.HTML.Decode`). Entries
//!    that need it are rare, but a `&amp;` that reached the engine unescaped
//!    would be typed as five characters.
//!
//! The file also carries two base64 PNGs (`<ImageNormalShift>`,
//! `<ImageAltGrShift>`, about 2 MB together). They are skipped by not being
//! read: only `<KeyData>` children and the three header fields are looked at.

use std::collections::BTreeMap;

use quick_xml::Reader;
use quick_xml::events::{BytesEnd, BytesStart, Event};

use crate::keymap::{Suffix, parse_legacy_name};
use crate::{Layout, LayoutError, LayoutId, TypingStyle};

/// The `AvroKeyboardVersion` this reader accepts, the same one `LoadLayout`
/// accepts.
pub const SUPPORTED_VERSION: &str = "5";

/// A parsed layout file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    /// The layout the file describes.
    pub layout: Layout,
    /// Key names the file defines that this build does not model.
    ///
    /// Kept rather than dropped silently: a name in this list is a key the
    /// user's layout expects to work and the engine will not answer, which is
    /// worth reporting at load time. Real files currently produce none.
    pub ignored_keys: Vec<String>,
}

/// Reads a `.avrolayout` document.
pub fn parse(xml: &str) -> Result<Parsed, LayoutError> {
    let mut reader = Reader::from_str(xml);
    let mut version: Option<String> = None;
    let mut layout_name: Option<String> = None;
    let mut keys: BTreeMap<(u32, Suffix), String> = BTreeMap::new();
    let mut ignored_keys: Vec<String> = Vec::new();

    let mut in_key_data = false;
    let mut current_key: Option<String> = None;
    let mut text = String::new();
    // Depth is tracked so a truncated document is an error: the Pascal loader
    // throws on a malformed XML file, and half a layout is worse than none.
    let mut depth = 0usize;

    loop {
        let event = reader
            .read_event()
            .map_err(|error| LayoutError::InvalidSchema(format!("XML: {error}")))?;

        match event {
            Event::Start(start) => {
                depth += 1;
                let name = local_name(&start);
                if name == "KeyData" {
                    in_key_data = true;
                } else if in_key_data {
                    current_key = Some(name);
                }
                text.clear();
            }
            Event::Empty(empty) => {
                // `<Key_X_Normal/>` — an entry that exists and is empty.
                if in_key_data {
                    let name = local_name(&empty);
                    if let Some(name) = current_key.take().or(Some(name)) {
                        insert_key(&mut keys, &mut ignored_keys, &name, String::new());
                    }
                }
            }
            Event::End(end) => {
                depth = depth.saturating_sub(1);
                let name = end_name(&end);
                if name == "KeyData" {
                    in_key_data = false;
                } else if in_key_data {
                    if let Some(key) = current_key.take() {
                        insert_key(&mut keys, &mut ignored_keys, &key, text.clone());
                    }
                } else if name == "AvroKeyboardVersion" {
                    version = Some(text.trim().to_owned());
                } else if name == "LayoutName" {
                    layout_name = Some(text.trim().to_owned());
                }
                text.clear();
            }
            Event::Text(chunk) => {
                let decoded = chunk
                    .decode()
                    .map_err(|error| LayoutError::InvalidSchema(format!("XML text: {error}")))?;
                // Whitespace between tags is not part of a value. Delphi's XML
                // document does not keep insignificant whitespace, so a value
                // written as `<Key_A_Normal>\n  <![CDATA[ৃ]]>\n</Key_A_Normal>`
                // is `ৃ`, not `\n  ৃ\n`. Text that is *not* whitespace-only is
                // kept, and CDATA is always kept verbatim, so a deliberate
                // space survives.
                if !decoded.trim().is_empty() {
                    text.push_str(&unescape_html(&decoded));
                }
            }
            Event::CData(chunk) => {
                let decoded = chunk
                    .decode()
                    .map_err(|error| LayoutError::InvalidSchema(format!("XML CDATA: {error}")))?;
                // CDATA is not XML-escaped, but `LoadLayout` runs
                // `TNetEncoding.HTML.Decode` over the value whichever node it
                // came from, so `&amp;` inside CDATA is still an ampersand.
                text.push_str(&unescape_html(&decoded));
            }
            Event::Eof => break,
            _ => {}
        }
    }

    if depth != 0 {
        return Err(LayoutError::InvalidSchema(
            "document ends with unclosed elements".to_owned(),
        ));
    }

    let version = version.unwrap_or_default();
    if version != SUPPORTED_VERSION {
        return Err(LayoutError::UnsupportedVersion(version));
    }

    let name = layout_name.unwrap_or_default();
    let layout = Layout {
        id: LayoutId::new(name.as_str()),
        name,
        // Delphi decides old versus modern typing from a global setting, not
        // from the layout, so a fixed layout supports both styles.
        styles: vec![TypingStyle::Modern, TypingStyle::Old],
        keys,
    };

    Ok(Parsed {
        layout,
        ignored_keys,
    })
}

/// Stores one key entry, or records that this build cannot model its name.
fn insert_key(
    keys: &mut BTreeMap<(u32, Suffix), String>,
    ignored: &mut Vec<String>,
    name: &str,
    value: String,
) {
    match parse_legacy_name(name) {
        Some(slot) => {
            keys.insert(slot, value);
        }
        None => ignored.push(name.to_owned()),
    }
}

/// The local name of a start tag, without any namespace prefix.
fn local_name(element: &BytesStart<'_>) -> String {
    String::from_utf8_lossy(element.name().local_name().as_ref()).into_owned()
}

/// The local name of an end tag.
fn end_name(element: &BytesEnd<'_>) -> String {
    String::from_utf8_lossy(element.name().as_ref()).into_owned()
}

/// Decodes the five XML entities and numeric character references.
///
/// This is the subset of `TNetEncoding.HTML.Decode` that can appear in a layout
/// value. An unknown entity is left as written: guessing would turn a typo into
/// different text, which is worse than a visible `&foo;`.
#[must_use]
pub fn unescape_html(input: &str) -> String {
    if !input.contains('&') {
        return input.to_owned();
    }

    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp..];
        let Some(semi) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let entity = &tail[1..semi];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => match decode_numeric(entity) {
                Some(character) => out.push(character),
                None => out.push_str(&tail[..=semi]),
            },
        }
        rest = &tail[semi + 1..];
    }

    out.push_str(rest);
    out
}

/// `#NN` (decimal) or `#xHH` (hex) to a character.
fn decode_numeric(entity: &str) -> Option<char> {
    let digits = entity.strip_prefix('#')?;
    let code = match digits.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => digits.parse::<u32>().ok()?,
    };
    char::from_u32(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::vk;

    const DOC: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Layout>
  <AvroKeyboardVersion>5</AvroKeyboardVersion>
  <LayoutName>
    <![CDATA[National (Jatiya)]]>
  </LayoutName>
  <LayoutVersion><![CDATA[1]]></LayoutVersion>
  <ImageNormalShift>iVBORw0KGgo=</ImageNormalShift>
  <KeyData>
    <Key_A_Normal>
      <![CDATA[ৃ]]>
    </Key_A_Normal>
    <Key_A_Shift><![CDATA[র]]></Key_A_Shift>
    <Key_OEM1_Normal><![CDATA[&amp;]]></Key_OEM1_Normal>
    <Num0><![CDATA[০]]></Num0>
    <Key_A_AltGr/>
  </KeyData>
</Layout>"#;

    #[test]
    fn a_layout_document_loads_its_header_and_keys() {
        let parsed = parse(DOC).expect("the document is valid");
        let layout = &parsed.layout;

        assert_eq!(layout.name, "National (Jatiya)");
        assert_eq!(layout.id.as_str(), "National (Jatiya)");
        assert_eq!(layout.styles, vec![TypingStyle::Modern, TypingStyle::Old]);
        assert_eq!(
            layout.character_for(vk::LETTER_A, crate::keymap::KeyState::plain()),
            Some("ৃ"),
        );
        assert!(parsed.ignored_keys.is_empty());
    }

    #[test]
    fn a_numpad_entry_is_reachable_and_an_empty_entry_is_not_missing() {
        let parsed = parse(DOC).expect("the document is valid");

        let bangla = crate::keymap::KeyState {
            settings: crate::keymap::Settings {
                numpad_bangla: true,
                ..Default::default()
            },
            ..crate::keymap::KeyState::plain()
        };
        assert_eq!(parsed.layout.character_for(vk::NUMPAD_0, bangla), Some("০"),);

        // `<Key_A_AltGr/>` exists and is empty; that is not the same as absent.
        let alt_gr = crate::keymap::KeyState {
            alt_gr: true,
            ..crate::keymap::KeyState::plain()
        };
        assert_eq!(parsed.layout.character_for(vk::LETTER_A, alt_gr), Some(""),);
    }

    #[test]
    fn a_value_is_html_unescaped() {
        let parsed = parse(DOC).expect("the document is valid");
        assert_eq!(
            parsed
                .layout
                .character_for(vk::OEM_1, crate::keymap::KeyState::plain()),
            Some("&"),
        );
    }

    #[test]
    fn any_other_version_is_refused() {
        let old = DOC.replace(
            "<AvroKeyboardVersion>5</AvroKeyboardVersion>",
            "<AvroKeyboardVersion>4</AvroKeyboardVersion>",
        );
        assert_eq!(
            parse(&old).map(|_| ()),
            Err(LayoutError::UnsupportedVersion("4".to_owned())),
        );
    }

    #[test]
    fn a_name_this_build_does_not_model_is_reported_not_dropped() {
        let document = DOC.replace(
            "<Key_A_AltGr/>",
            "<Key_A_AltGr/><Key_F13_Normal><![CDATA[x]]></Key_F13_Normal>",
        );
        let parsed = parse(&document).expect("the document is valid");
        assert_eq!(parsed.ignored_keys, vec!["Key_F13_Normal".to_owned()]);
    }

    #[test]
    fn a_broken_document_is_a_schema_error() {
        assert!(matches!(
            parse("<Layout><AvroKeyboardVersion>5"),
            Err(LayoutError::InvalidSchema(_)),
        ));
    }

    #[test]
    fn html_entities_decode() {
        assert_eq!(unescape_html("&amp;&lt;&gt;&quot;&apos;"), "&<>\"'");
        assert_eq!(unescape_html("&#2478;"), "ম");
        assert_eq!(unescape_html("&#x9AC;"), "ব");
        assert_eq!(unescape_html("plain text"), "plain text");
        assert_eq!(unescape_html("&unknown;"), "&unknown;");
        assert_eq!(unescape_html("trailing &amp"), "trailing &amp");
    }
}
