//! The JSON layout schema (docs/DECISIONS.md R-D29).
//!
//! The XML reader in [`crate::avrolayout`] is what Avro ships today. This
//! module is the format meant to replace it: the same data, without CDATA,
//! without HTML entities and with an explicit layout id instead of reading the
//! id off the display name.
//!
//! ```json
//! {
//!   "schema": 1,
//!   "version": 5,
//!   "id": "avro-jatiyo",
//!   "name": "National (Jatiya)",
//!   "styles": ["modern", "old"],
//!   "keys": {
//!     "Key_A_Normal": "ৃ",
//!     "Key_A_Shift": "র",
//!     "Num0": "০"
//!   }
//! }
//! ```
//!
//! The key names are the same legacy names the XML uses ([`keymap::legacy_name`]
//! writes them), because they are exactly the layout slots the engine keys on
//! and [`Layout::insert_legacy_key`] is the one validated path into that map.
//! Values are literal text: there is no HTML decoding, so an ampersand is
//! written `&`, not `&amp;`.
//!
//! `name` defaults to `id` and `styles` to both styles, so a fixed-layout file
//! can leave both out. Everything else is required. Unknown fields and unknown
//! key names are errors, not silent drops: a typo in a key name would otherwise
//! type nothing at all in that slot.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{Layout, LayoutError, LayoutId, TypingStyle};

/// The schema version this reader understands.
pub const SCHEMA_VERSION: u32 = 1;

/// The layout version this reader understands, mirroring
/// [`crate::avrolayout::SUPPORTED_VERSION`].
pub const LAYOUT_VERSION: u32 = 5;

/// The document as serde sees it, before the semantic checks.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u32,
    version: u32,
    id: String,
    name: Option<String>,
    styles: Option<Vec<String>>,
    keys: BTreeMap<String, String>,
}

/// Reads a JSON layout document.
pub fn load(document: &[u8]) -> Result<Layout, LayoutError> {
    let document: Document = serde_json::from_slice(document)
        .map_err(|error| LayoutError::InvalidSchema(format!("JSON: {error}")))?;

    if document.schema != SCHEMA_VERSION {
        return Err(LayoutError::InvalidSchema(format!(
            "schema: expected {SCHEMA_VERSION}, found {}",
            document.schema
        )));
    }
    if document.version != LAYOUT_VERSION {
        return Err(LayoutError::UnsupportedVersion(
            document.version.to_string(),
        ));
    }
    if document.id.trim().is_empty() {
        return Err(LayoutError::InvalidSchema(
            "id: must not be empty".to_owned(),
        ));
    }

    let name = document.name.unwrap_or_else(|| document.id.clone());
    let styles = match document.styles {
        None => vec![TypingStyle::Modern, TypingStyle::Old],
        Some(spellings) => {
            if spellings.is_empty() {
                return Err(LayoutError::InvalidSchema(
                    "styles: at least one style is required".to_owned(),
                ));
            }
            let mut styles = Vec::with_capacity(spellings.len());
            for (index, spelling) in spellings.iter().enumerate() {
                let style = TypingStyle::parse(spelling).map_err(|error| match error {
                    LayoutError::InvalidSchema(why) => {
                        LayoutError::InvalidSchema(format!("styles[{index}]: {why}"))
                    }
                    other => other,
                })?;
                if !styles.contains(&style) {
                    styles.push(style);
                }
            }
            styles
        }
    };

    let mut layout = Layout {
        id: LayoutId::new(document.id),
        name,
        styles,
        keys: BTreeMap::new(),
    };
    for (name, output) in document.keys {
        layout
            .insert_legacy_key(&name, output)
            .map_err(|error| match error {
                LayoutError::InvalidSchema(why) => {
                    LayoutError::InvalidSchema(format!("keys.{name}: {why}"))
                }
                other => other,
            })?;
    }
    Ok(layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::avrolayout;
    use crate::keymap::{KeyState, Settings, vk};
    use serde_json::{Value, json};

    fn load_value(value: &Value) -> Result<Layout, LayoutError> {
        load(&serde_json::to_vec(value).expect("a JSON document"))
    }

    fn sample() -> Value {
        json!({
            "schema": 1,
            "version": 5,
            "id": "avro-jatiyo",
            "name": "National (Jatiya)",
            "styles": ["modern", "old"],
            "keys": {
                "Key_A_Normal": "ৃ",
                "Key_A_Shift": "র",
                "Key_A_AltGr": "",
                "Key_OEM1_Normal": "&",
                "Num0": "০"
            }
        })
    }

    #[test]
    fn a_document_loads_its_header_and_keys() {
        let layout = load_value(&sample()).expect("the document is valid");
        assert_eq!(layout.id.as_str(), "avro-jatiyo");
        assert_eq!(layout.name, "National (Jatiya)");
        assert_eq!(layout.styles, vec![TypingStyle::Modern, TypingStyle::Old]);
        assert_eq!(
            layout.character_for(vk::LETTER_A, KeyState::plain()),
            Some("ৃ"),
        );
        assert_eq!(
            layout.character_for(vk::OEM_1, KeyState::plain()),
            Some("&"),
        );

        let bangla_numpad = KeyState {
            settings: Settings {
                numpad_bangla: true,
                ..Settings::default()
            },
            ..KeyState::plain()
        };
        assert_eq!(layout.character_for(vk::NUMPAD_0, bangla_numpad), Some("০"),);

        // An empty value exists; that is not the same as a missing key.
        let alt_gr = KeyState {
            alt_gr: true,
            ..KeyState::plain()
        };
        assert_eq!(layout.character_for(vk::LETTER_A, alt_gr), Some(""),);
    }

    #[test]
    fn name_defaults_to_the_id_and_styles_default_to_both() {
        let mut document = sample();
        document.as_object_mut().unwrap().remove("name");
        document.as_object_mut().unwrap().remove("styles");
        let layout = load_value(&document).expect("the document is valid");
        assert_eq!(layout.name, "avro-jatiyo");
        assert_eq!(layout.styles, vec![TypingStyle::Modern, TypingStyle::Old]);
    }

    #[test]
    fn every_shipped_fixture_converts_to_json_and_back() {
        let fixtures =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
        let mut checked = 0usize;
        for entry in std::fs::read_dir(&fixtures).expect("the fixture directory") {
            let path = entry.expect("a directory entry").path();
            if path.extension().and_then(|value| value.to_str()) != Some("avrolayout") {
                continue;
            }
            checked += 1;
            let xml = std::fs::read_to_string(&path).expect("a fixture");
            let from_xml = avrolayout::parse(&xml)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
                .layout;

            // The XML file has no id field; its id is its display name. The
            // JSON document says so explicitly, which is the change R-D29
            // introduces.
            let mut keys = serde_json::Map::new();
            for (&(vk_code, suffix), output) in &from_xml.keys {
                let name = crate::keymap::legacy_name(vk_code, suffix).expect("a named key");
                keys.insert(name, Value::String(output.clone()));
            }
            let document = json!({
                "schema": SCHEMA_VERSION,
                "version": LAYOUT_VERSION,
                "id": from_xml.id.as_str(),
                "name": from_xml.name,
                "styles": from_xml.styles.iter().map(|style| style.as_str()).collect::<Vec<_>>(),
                "keys": keys,
            });
            let from_json =
                load_value(&document).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            assert_eq!(from_json, from_xml, "{}", path.display());
        }
        assert_eq!(checked, 7, "all seven shipped layouts are covered");
    }

    #[test]
    fn a_wrong_schema_version_is_refused() {
        let mut document = sample();
        document["schema"] = json!(2);
        assert_eq!(
            load_value(&document),
            Err(LayoutError::InvalidSchema(
                "schema: expected 1, found 2".to_owned()
            )),
        );
    }

    #[test]
    fn a_wrong_layout_version_is_refused() {
        let mut document = sample();
        document["version"] = json!(4);
        assert_eq!(
            load_value(&document),
            Err(LayoutError::UnsupportedVersion("4".to_owned())),
        );
    }

    #[test]
    fn an_empty_id_is_refused() {
        let mut document = sample();
        document["id"] = json!(" ");
        assert_eq!(
            load_value(&document),
            Err(LayoutError::InvalidSchema(
                "id: must not be empty".to_owned()
            )),
        );
    }

    #[test]
    fn an_unknown_style_is_refused_with_its_index() {
        let mut document = sample();
        document["styles"] = json!(["modern", "future"]);
        assert_eq!(
            load_value(&document),
            Err(LayoutError::InvalidSchema(
                "styles[1]: unknown style `future`".to_owned()
            )),
        );
    }

    #[test]
    fn an_empty_style_list_is_refused() {
        let mut document = sample();
        document["styles"] = json!([]);
        assert_eq!(
            load_value(&document),
            Err(LayoutError::InvalidSchema(
                "styles: at least one style is required".to_owned()
            )),
        );
    }

    #[test]
    fn an_unknown_key_name_is_refused_with_its_field_path() {
        let mut document = sample();
        document["keys"]["Key_F13_Normal"] = json!("x");
        let error = load_value(&document).expect_err("the name is not modelled");
        assert_eq!(
            error,
            LayoutError::InvalidSchema(
                "keys.Key_F13_Normal: unknown key name `Key_F13_Normal`".to_owned()
            ),
        );
    }

    #[test]
    fn a_missing_field_or_an_unknown_one_is_a_json_error() {
        let mut document = sample();
        document.as_object_mut().unwrap().remove("keys");
        let error = load_value(&document).expect_err("keys is required");
        assert!(matches!(error, LayoutError::InvalidSchema(ref why) if why.starts_with("JSON:")));

        let mut document = sample();
        document["extra"] = json!(true);
        let error = load_value(&document).expect_err("unknown fields are refused");
        assert!(matches!(error, LayoutError::InvalidSchema(ref why) if why.starts_with("JSON:")));

        assert!(matches!(
            load(b"{ not json"),
            Err(LayoutError::InvalidSchema(ref why)) if why.starts_with("JSON:"),
        ));
    }

    #[test]
    fn duplicate_styles_collapse_but_order_is_kept() {
        let mut document = sample();
        document["styles"] = json!(["old", "modern", "old"]);
        let layout = load_value(&document).expect("the document is valid");
        assert_eq!(layout.styles, vec![TypingStyle::Old, TypingStyle::Modern]);
    }
}
