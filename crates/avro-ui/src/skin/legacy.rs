//! The legacy v5 reader: the Delphi `.avroskin` as the original loads it
//! (`docs/SKIN_FORMAT.md` §6).
//!
//! The format keeps everything in the file and nothing in the loader: the bar's
//! size, each control's rectangle, whether the control exists at all, and every
//! state as a base64 BMP. That is why this reader returns geometry in the same
//! [`Rect`] and [`ButtonDecl`] shapes as the vector manifest — Phase 7 draws
//! both skins through one path — and why nothing here may assume 285×30: the
//! shipped bars run from 248×28 to 339×29, and the default is only one of them.
//!
//! Two facts decide the shape of the code:
//!
//! * **`AvroKeyboardVersion` is the discriminator, not the root element.** Four
//!   shipped skins are `<Skin>`-rooted v5 documents; the original's own loader
//!   never looks at the root, and [`sniff`](crate::skin::sniff) is reused here so
//!   the rule has one implementation.
//! * **`<Name>Added` = 0 means the control does not exist.** Not "is invisible":
//!   the bar must neither draw it nor hit-test it, so it produces no
//!   [`ButtonDecl`] and its art nodes may be absent.

use std::collections::HashMap;

use base64::Engine as _;
use roxmltree::{Document, Node};

use crate::skin::bmp;
use crate::skin::render::{AssetRef, RgbaImage};
use crate::skin::sniff::legacy_version;
use crate::skin::{ButtonDecl, Limits, Rect, SkinError, State};

/// The nine controls, with the Delphi name the file uses for each.
pub(crate) const LEGACY_CONTROLS: [(&str, &str); 9] = [
    ("avro-icon", "AvroIcon"),
    ("keyboard-mode", "KeyboardMode"),
    ("keyboard-layout", "KeyboardLayout"),
    ("layout-viewer", "LayoutViewer"),
    ("avro-mouse", "AvroMouse"),
    ("tools", "Tools"),
    ("web", "Web"),
    ("help", "Help"),
    ("exit", "Exit"),
];

/// The two strings the legacy mode button bakes into its pixels.
///
/// The format has no label field: the words are drawn into six separate BMPs.
/// These are the strings those six files are mapped to, in the order the original
/// shows them.
const MODE_LABELS: [&str; 2] = ["English", "বাংলা"];

/// A legacy v5 skin, as the original would load it.
#[derive(Debug)]
pub struct LegacySkin {
    /// `<SkinName>`, when it is not empty.
    pub name: Option<String>,
    /// `<DesignerName>`, when it is not empty.
    pub designer: Option<String>,
    /// `<DesignerComment>`, when it is not empty.
    pub comment: Option<String>,
    /// The bar's size, from `TopBarWidth`/`TopBarHeight`.
    pub bar: (u32, u32),
    /// One entry per control the skin declares as present, in the format's order.
    pub buttons: Vec<ButtonDecl>,
    /// `<Preview>`, when the file has one and it decodes.
    pub preview: Option<RgbaImage>,
    /// Every state picture, keyed by control, state and label.
    images: HashMap<(String, State, Option<String>), RgbaImage>,
}

impl LegacySkin {
    /// Parses a legacy v5 skin.
    ///
    /// Named and shaped like [`VectorSkin::load`](crate::skin::VectorSkin::load)
    /// so Phase 7 selects a reader without caring which format it is holding.
    ///
    /// # Errors
    ///
    /// See [`parse`], which this wraps.
    pub fn load(bytes: &[u8], limits: &Limits) -> Result<Self, SkinError> {
        parse(bytes, limits)
    }

    /// The picture for one reference, if the skin ships it.
    ///
    /// The fallbacks are the format's own: an absent `over`/`down` reuses
    /// `normal`, and the mode button's label is part of the key because its
    /// words are part of its pixels.
    #[must_use]
    pub fn image(&self, asset: &AssetRef<'_>) -> Option<&RgbaImage> {
        let key = |state: State| (String::from(asset.id), state, asset.label.map(String::from));
        self.images
            .get(&key(asset.state))
            .or_else(|| self.images.get(&key(State::Normal)))
    }

    /// The control with this id, if the skin declares it present.
    #[must_use]
    pub fn button(&self, id: &str) -> Option<&ButtonDecl> {
        self.buttons.iter().find(|button| button.id == id)
    }

    /// Every picture in the skin, for `skin check` and `skin diff`.
    pub fn images(&self) -> impl Iterator<Item = (&String, State, Option<&str>, &RgbaImage)> {
        self.images
            .iter()
            .map(|((id, state, label), image)| (id, *state, label.as_deref(), image))
    }

    /// The display name a picker shows: the file's own, or `None` for the id.
    #[must_use]
    pub fn display_name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

/// Parses a legacy v5 skin.
///
/// # Errors
///
/// [`SkinError::UnsupportedVersion`] for anything that is not version 5 (the
/// version rule is [`sniff`](crate::skin::sniff)'s, reused rather than
/// re-implemented); [`SkinError::Malformed`] for XML that will not parse;
/// [`SkinError::MissingNode`] for a required node, naming it;
/// [`SkinError::DuplicateElement`] for a node that appears twice;
/// [`SkinError::BadBitmap`] and friends from [`bmp`]; and
/// [`SkinError::BadRect`] when an art node's size disagrees with the rectangle
/// the file declares for it.
fn parse(bytes: &[u8], limits: &Limits) -> Result<LegacySkin, SkinError> {
    if bytes.len() > limits.max_bytes {
        return Err(SkinError::TooLarge {
            bytes: bytes.len(),
            limit: limits.max_bytes,
        });
    }
    // The same rule the sniffer uses: the version node decides, and a v4 file is
    // refused with its version in the message before any node is read.
    let at = crate::skin::sniff::preamble(bytes)?;
    legacy_version(bytes, at)?;

    let document = document(bytes, at)?;
    let root = document.root_element();

    let bar = (
        required_integer(root, "TopBarWidth")?,
        required_integer(root, "TopBarHeight")?,
    );
    if bar.0 == 0 || bar.1 == 0 {
        return Err(SkinError::BadRect {
            what: String::from("TopBarWidth/TopBarHeight"),
            why: format!("the bar must be at least 1x1, not {}x{}", bar.0, bar.1),
        });
    }
    if bar.0 > limits.max_canvas || bar.1 > limits.max_canvas {
        return Err(SkinError::BadRect {
            what: String::from("TopBarWidth/TopBarHeight"),
            why: format!(
                "a {}x{} bar is larger than the {}px limit",
                bar.0, bar.1, limits.max_canvas,
            ),
        });
    }

    let mut skin = LegacySkin {
        name: optional_text(root, "SkinName")?,
        designer: optional_text(root, "DesignerName")?,
        comment: optional_text(root, "DesignerComment")?,
        bar,
        buttons: Vec::new(),
        preview: None,
        images: HashMap::new(),
    };

    // The backdrop is the one node a skin cannot do without: without it there is
    // no bar, only buttons floating on the desktop.
    let main = optional_image(root, "TopBarMain", limits)?
        .ok_or_else(|| SkinError::MissingNode(String::from("TopBarMain")))?;
    if main.width == 0 || main.height == 0 {
        return Err(SkinError::BadRect {
            what: String::from("TopBarMain"),
            why: String::from("the bar's own picture is empty"),
        });
    }
    skin.images
        .insert((String::from("background"), State::Normal, None), main);

    if let Some(preview) = optional_image(root, "Preview", limits)? {
        skin.preview = Some(preview);
    }

    for (id, delphi) in LEGACY_CONTROLS {
        if !added(root, delphi)? {
            continue;
        }
        let draw = control_rect(root, delphi, bar)?;
        skin.buttons.push(ButtonDecl {
            id: String::from(id),
            draw,
            // The legacy format has no hit rectangles. The original gives the
            // emblem a wider clickable area, and `trace` records that as skin
            // data in the vector format; here, absent data means the draw rect.
            hit: draw,
        });
        if id == "keyboard-mode" {
            for label in MODE_LABELS {
                let delphi_label = if label == "English" {
                    "English"
                } else {
                    "Bangla"
                };
                for state in [State::Normal, State::Over, State::Down] {
                    let node = mode_node_name(delphi_label, state);
                    let Some(image) = optional_image(root, &node, limits)? else {
                        // `over`/`down` may be absent and fall back to `normal`;
                        // a missing `normal` for a present control is an error.
                        if state == State::Normal {
                            return Err(SkinError::MissingNode(node));
                        }
                        continue;
                    };
                    check_size(&image, draw, &node)?;
                    skin.images
                        .insert((String::from(id), state, Some(String::from(label))), image);
                }
            }
            continue;
        }
        for state in [State::Normal, State::Over, State::Down] {
            let node = format!("{delphi}{}", state_node_suffix(state));
            let Some(image) = optional_image(root, &node, limits)? else {
                if state == State::Normal {
                    return Err(SkinError::MissingNode(node));
                }
                continue;
            };
            check_size(&image, draw, &node)?;
            skin.images.insert((String::from(id), state, None), image);
        }
    }

    if skin.buttons.is_empty() {
        return Err(SkinError::MissingNode(String::from(
            "at least one control with <Name>Added>1",
        )));
    }
    Ok(skin)
}

/// The node name of a mode tile: `KeyboardModeEnglishNormal` and friends.
fn mode_node_name(label: &str, state: State) -> String {
    let suffix = state_node_suffix(state);
    format!("KeyboardMode{label}{suffix}")
}

/// `Normal`, `Over` or `Down`, as the file spells the suffix.
fn state_node_suffix(state: State) -> &'static str {
    match state {
        State::Normal => "Normal",
        State::Over => "Over",
        State::Down => "Down",
    }
}

/// `true` when `<Name>Added` is absent or says `1`.
///
/// An absent flag means the control is there: eight of the twelve shipped files
/// carry every flag explicitly, and a file that omits one is not asking for the
/// control to disappear.
fn added(root: Node<'_, '_>, delphi: &str) -> Result<bool, SkinError> {
    let node = format!("{delphi}Added");
    match node_of(root, &node)? {
        None => Ok(true),
        Some(node) => {
            let value = node.text().unwrap_or_default().trim();
            match value {
                "0" => Ok(false),
                "1" => Ok(true),
                other => Err(SkinError::InvalidAttribute {
                    element: node.tag_name().name().to_owned(),
                    attribute: String::from("value"),
                    why: format!("`{other}` is not 0 or 1"),
                }),
            }
        }
    }
}

/// A control's `<Name>Left/Top/Width/Height`, checked against the bar.
fn control_rect(root: Node<'_, '_>, delphi: &str, bar: (u32, u32)) -> Result<Rect, SkinError> {
    let left = required_integer(root, &format!("{delphi}Left"))?;
    let top = required_integer(root, &format!("{delphi}Top"))?;
    let width = required_integer(root, &format!("{delphi}Width"))?;
    let height = required_integer(root, &format!("{delphi}Height"))?;
    let rect = Rect::new(left, top, width, height);
    if width == 0 || height == 0 {
        return Err(SkinError::BadRect {
            what: String::from(delphi),
            why: String::from("width and height must be at least 1"),
        });
    }
    if !rect.is_inside(bar.0, bar.1) {
        return Err(SkinError::BadRect {
            what: String::from(delphi),
            why: format!(
                "`{left},{top},{width},{height}` is not inside the {}x{} bar",
                bar.0, bar.1,
            ),
        });
    }
    Ok(rect)
}

/// An art node's pixels must be the size the file declares for the control.
fn check_size(image: &RgbaImage, draw: Rect, node: &str) -> Result<(), SkinError> {
    if image.width != draw.w || image.height != draw.h {
        return Err(SkinError::BadRect {
            what: String::from(node),
            why: format!(
                "the picture is {}x{} but the control's rectangle is {}x{}",
                image.width, image.height, draw.w, draw.h,
            ),
        });
    }
    Ok(())
}

/// The document, parsed from its root element.
fn document(bytes: &[u8], at: usize) -> Result<Document<'_>, SkinError> {
    let text = std::str::from_utf8(&bytes[at..])
        .map_err(|_| SkinError::Malformed(String::from("the file is not UTF-8")))?;
    Document::parse_with_options(text, Default::default())
        .map_err(|error| SkinError::Malformed(error.to_string()))
}

/// The one element called `name`, refused when it appears twice.
fn node_of<'a, 'input>(
    root: Node<'a, 'input>,
    name: &str,
) -> Result<Option<Node<'a, 'input>>, SkinError> {
    let mut found = root
        .children()
        .filter(|child| child.is_element() && child.tag_name().name() == name);
    let first = found.next();
    if found.next().is_some() {
        return Err(SkinError::DuplicateElement(String::from(name)));
    }
    Ok(first)
}

/// A text node's trimmed content, `None` when absent or empty.
///
/// CDATA is taken literally, as XML requires: `Avro Classic`'s comment contains
/// the four characters `&amp;` inside its CDATA, and unescaping them would show a
/// string the file does not contain.
fn optional_text(root: Node<'_, '_>, name: &str) -> Result<Option<String>, SkinError> {
    let Some(node) = node_of(root, name)? else {
        return Ok(None);
    };
    let text = node.text().unwrap_or_default().trim();
    Ok((!text.is_empty()).then(|| String::from(text)))
}

/// A required integer node.
fn required_integer(root: Node<'_, '_>, name: &str) -> Result<u32, SkinError> {
    let node = node_of(root, name)?.ok_or_else(|| SkinError::MissingNode(String::from(name)))?;
    let raw = node.text().unwrap_or_default().trim();
    raw.parse::<u32>().map_err(|_| SkinError::InvalidAttribute {
        element: String::from(name),
        attribute: String::from("value"),
        why: format!("`{raw}` is not a whole number"),
    })
}

/// A base64 image node, decoded.
///
/// Whitespace inside the node is legal and is stripped: the files indent their
/// payloads for readability, and the base64 alphabet has none.
fn optional_image(
    root: Node<'_, '_>,
    name: &str,
    limits: &Limits,
) -> Result<Option<RgbaImage>, SkinError> {
    let Some(node) = node_of(root, name)? else {
        return Ok(None);
    };
    let encoded = node.text().unwrap_or_default();
    let cleaned: String = encoded.split_whitespace().collect();
    if cleaned.is_empty() {
        return Err(SkinError::BadBitmap(format!("`<{name}>` is empty")));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(cleaned.as_bytes())
        .map_err(|error| {
            SkinError::BadBitmap(format!("`<{name}>` is not valid base64: {error}"))
        })?;
    let image = bmp::decode(&bytes, limits)?;
    Ok(Some(image))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::BUTTON_IDS;
    use base64::engine::general_purpose::STANDARD;

    /// A 2x2 24 bpp BMP: bottom row (0x030201, 0x060504), top row (0x302010,
    /// 0x332211), each row padded to 8 bytes.
    fn bmp_2x2() -> Vec<u8> {
        let mut header = Vec::new();
        let payload_len = 16_usize;
        let total = 54 + payload_len;
        header.extend_from_slice(b"BM");
        header.extend_from_slice(&(total as u32).to_le_bytes());
        header.extend_from_slice(&0_u32.to_le_bytes());
        header.extend_from_slice(&54_u32.to_le_bytes());
        header.extend_from_slice(&40_u32.to_le_bytes());
        header.extend_from_slice(&2_i32.to_le_bytes());
        header.extend_from_slice(&2_i32.to_le_bytes());
        header.extend_from_slice(&1_u16.to_le_bytes());
        header.extend_from_slice(&24_u16.to_le_bytes());
        header.extend_from_slice(&0_u32.to_le_bytes());
        // `payload_len` is a `usize`; the header field is a DWORD.
        header.extend_from_slice(&(payload_len as u32).to_le_bytes());
        header.extend_from_slice(&0_i32.to_le_bytes());
        header.extend_from_slice(&0_i32.to_le_bytes());
        header.extend_from_slice(&0_u32.to_le_bytes());
        header.extend_from_slice(&0_u32.to_le_bytes());
        header.extend_from_slice(&[
            0x03, 0x02, 0x01, 0x06, 0x05, 0x04, 0, 0, // bottom row
            0x30, 0x20, 0x10, 0x33, 0x22, 0x11, 0, 0, // top row
        ]);
        header
    }

    fn b64(bytes: &[u8]) -> String {
        STANDARD.encode(bytes)
    }

    /// A minimal v5 skin: a 2x2 bar, every control present, one art node each.
    fn skin_xml(extra: &str) -> String {
        let image = b64(&bmp_2x2());
        let mut xml = String::from(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<Layout>
  <AvroKeyboardVersion>5</AvroKeyboardVersion>
  <SkinName><![CDATA[Test Skin]]></SkinName>
  <SkinVersion><![CDATA[1.0]]></SkinVersion>
  <DesignerName><![CDATA[Me]]></DesignerName>
  <DesignerComment><![CDATA[A &amp; B]]></DesignerComment>
"#,
        );
        xml.push_str(&format!("  <Preview>{image}</Preview>\n"));
        for (_, delphi) in LEGACY_CONTROLS {
            xml.push_str(&format!(
                "  <{delphi}Added>1</{delphi}Added>\n  <{delphi}Left>0</{delphi}Left>\n  <{delphi}Top>0</{delphi}Top>\n  <{delphi}Width>2</{delphi}Width>\n  <{delphi}Height>2</{delphi}Height>\n"
            ));
        }
        xml.push_str(&format!("  <TopBarMain>{image}</TopBarMain>\n"));
        xml.push_str("  <TopBarWidth>2</TopBarWidth>\n  <TopBarHeight>2</TopBarHeight>\n");
        for (id, delphi) in LEGACY_CONTROLS {
            if id == "keyboard-mode" {
                for label in ["English", "Bangla"] {
                    for suffix in ["Normal", "Over", "Down"] {
                        xml.push_str(&format!(
                            "  <KeyboardMode{label}{suffix}>{image}</KeyboardMode{label}{suffix}>\n"
                        ));
                    }
                }
            } else {
                for suffix in ["Normal", "Over", "Down"] {
                    xml.push_str(&format!("  <{delphi}{suffix}>{image}</{delphi}{suffix}>\n"));
                }
            }
        }
        xml.push_str(extra);
        xml.push_str("</Layout>");
        xml
    }

    fn decode_ok(xml: &str) -> LegacySkin {
        LegacySkin::load(xml.as_bytes(), &Limits::default()).expect("the fixture is a valid skin")
    }

    fn decode_err(xml: &str) -> SkinError {
        LegacySkin::load(xml.as_bytes(), &Limits::default())
            .expect_err("the fixture must be rejected")
    }

    #[test]
    fn the_metadata_and_the_geometry_come_from_the_file() {
        let skin = decode_ok(&skin_xml(""));
        assert_eq!(skin.name.as_deref(), Some("Test Skin"));
        assert_eq!(skin.designer.as_deref(), Some("Me"));
        assert_eq!(
            skin.comment.as_deref(),
            Some("A &amp; B"),
            "CDATA is literal",
        );
        assert_eq!(skin.bar, (2, 2));
        assert_eq!(skin.buttons.len(), 9, "all nine controls are present");
        for id in BUTTON_IDS {
            let button = skin.button(id).unwrap_or_else(|| panic!("{id} is missing"));
            assert_eq!(button.draw, Rect::new(0, 0, 2, 2));
            assert_eq!(
                button.hit, button.draw,
                "the legacy format has no hit rects"
            );
        }
        assert!(skin.preview.is_some());
    }

    #[test]
    fn the_bar_is_not_assumed_to_be_285_by_30() {
        // The shipped bars run 248x28 to 339x29; a reader that hard-coded the
        // default's numbers would draw every other skin in the wrong place.
        let xml = skin_xml("").replace(
            "<TopBarWidth>2</TopBarWidth>",
            "<TopBarWidth>9</TopBarWidth>",
        );
        let skin = decode_ok(&xml);
        assert_eq!(skin.bar, (9, 2));
        // The bar's own picture is whatever the file says, not the bar's size.
        let background = skin
            .image(&AssetRef::new("background", State::Normal, None))
            .expect("the backdrop is present");
        assert_eq!((background.width, background.height), (2, 2));
    }

    #[test]
    fn the_pictures_are_bottom_up_and_opaque() {
        let skin = decode_ok(&skin_xml(""));
        let image = skin
            .image(&AssetRef::new("tools", State::Normal, None))
            .expect("tools is present");
        assert_eq!(image.pixel(0, 0), Some([0x10, 0x20, 0x30, 255]));
        assert_eq!(image.pixel(0, 1), Some([0x01, 0x02, 0x03, 255]));
    }

    #[test]
    fn the_mode_tiles_are_keyed_by_label() {
        let skin = decode_ok(&skin_xml(""));
        assert!(
            skin.image(&AssetRef::new(
                "keyboard-mode",
                State::Normal,
                Some("English")
            ))
            .is_some(),
        );
        assert!(
            skin.image(&AssetRef::new("keyboard-mode", State::Normal, Some("বাংলা")))
                .is_some(),
        );
        assert!(
            skin.image(&AssetRef::new("keyboard-mode", State::Normal, Some("ANSI")))
                .is_none(),
            "a label the file did not draw has no picture",
        );
    }

    #[test]
    fn an_absent_state_falls_back_to_normal() {
        let xml = skin_xml("").replace(
            &format!("  <ToolsOver>{}</ToolsOver>\n", b64(&bmp_2x2())),
            "",
        );
        let skin = decode_ok(&xml);
        let normal = skin
            .image(&AssetRef::new("tools", State::Normal, None))
            .expect("normal is present");
        let over = skin
            .image(&AssetRef::new("tools", State::Over, None))
            .expect("over falls back");
        assert_eq!(normal, over);
    }

    #[test]
    fn added_zero_removes_the_control_and_its_art_may_be_absent() {
        let image = b64(&bmp_2x2());
        let xml = skin_xml("")
            .replace("<ExitAdded>1</ExitAdded>", "<ExitAdded>0</ExitAdded>")
            .replace(&format!("  <ExitNormal>{image}</ExitNormal>\n"), "");
        let skin = decode_ok(&xml);
        assert_eq!(skin.buttons.len(), 8);
        assert!(
            skin.button("exit").is_none(),
            "an absent control is not drawable and not clickable",
        );
    }

    #[test]
    fn a_missing_art_node_for_a_present_control_is_refused_naming_it() {
        let xml = skin_xml("").replace(
            &format!("  <HelpNormal>{}</HelpNormal>\n", b64(&bmp_2x2())),
            "",
        );
        assert_eq!(
            decode_err(&xml),
            SkinError::MissingNode(String::from("HelpNormal")),
        );
        // Renamed and closed, so the document still parses: the failure under
        // test is the absent node, not a mangled tag.
        let xml = skin_xml("")
            .replace("<TopBarMain>", "<TopBarMainX>")
            .replace("</TopBarMain>", "</TopBarMainX>");
        assert_eq!(
            decode_err(&xml),
            SkinError::MissingNode(String::from("TopBarMain")),
        );
    }

    #[test]
    fn art_that_disagrees_with_its_rectangle_is_refused_naming_both_sizes() {
        // A bar wide enough for the control, and a control box wider than its
        // picture: the disagreement is the point, not the bar's size.
        let xml = skin_xml("")
            .replace(
                "<TopBarWidth>2</TopBarWidth>",
                "<TopBarWidth>9</TopBarWidth>",
            )
            .replace("<ToolsWidth>2</ToolsWidth>", "<ToolsWidth>4</ToolsWidth>");
        let error = decode_err(&xml);
        match &error {
            SkinError::BadRect { what, why } => {
                assert_eq!(what, "ToolsNormal");
                assert!(why.contains("2x2"), "{why}");
                assert!(why.contains("4x2"), "{why}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn version_four_is_refused_through_the_same_rule() {
        let xml = skin_xml("").replace(
            "<AvroKeyboardVersion>5</AvroKeyboardVersion>",
            "<AvroKeyboardVersion>4</AvroKeyboardVersion>",
        );
        assert_eq!(
            decode_err(&xml),
            SkinError::UnsupportedVersion(String::from("4")),
        );
    }

    #[test]
    fn a_skin_root_with_version_five_loads_like_any_other() {
        // The four `Avro Flat` files look like this.
        let xml = skin_xml("")
            .replace("<Layout>", "<Skin>")
            .replace("</Layout>", "</Skin>");
        assert_eq!(decode_ok(&xml).bar, (2, 2));
    }

    #[test]
    fn duplicate_nodes_are_refused() {
        let xml = skin_xml("  <TopBarWidth>3</TopBarWidth>\n");
        assert_eq!(
            decode_err(&xml),
            SkinError::DuplicateElement(String::from("TopBarWidth")),
        );
        let xml = skin_xml(&format!(
            "  <ToolsNormal>{}</ToolsNormal>\n",
            b64(&bmp_2x2())
        ));
        assert_eq!(
            decode_err(&xml),
            SkinError::DuplicateElement(String::from("ToolsNormal")),
        );
    }

    #[test]
    fn whitespace_inside_a_payload_is_legal() {
        let image = b64(&bmp_2x2());
        let spaced = format!("{}\n    {}", &image[..8], &image[8..]);
        let xml = skin_xml("").replace(
            &format!("<ToolsNormal>{image}</ToolsNormal>"),
            &format!("<ToolsNormal>{spaced}</ToolsNormal>"),
        );
        assert!(decode_ok(&xml).button("tools").is_some());
    }

    #[test]
    fn a_bar_that_is_not_a_rectangle_is_refused() {
        let xml = skin_xml("  <TopBarHeight>0</TopBarHeight>\n")
            .replace("  <TopBarHeight>2</TopBarHeight>\n", "");
        assert!(matches!(decode_err(&xml), SkinError::BadRect { .. }));

        let xml = skin_xml("").replace("<ToolsLeft>0</ToolsLeft>", "<ToolsLeft>5</ToolsLeft>");
        assert!(
            matches!(&decode_err(&xml), SkinError::BadRect { why, .. } if why.contains("bar")),
            "a control outside the bar is a broken file",
        );
    }

    #[test]
    fn a_broken_payload_names_its_node() {
        let xml = skin_xml("").replace(
            &format!("<ToolsNormal>{}</ToolsNormal>", b64(&bmp_2x2())),
            "<ToolsNormal>not base64!!</ToolsNormal>",
        );
        let error = decode_err(&xml);
        assert!(
            matches!(&error, SkinError::BadBitmap(why) if why.contains("ToolsNormal")),
            "{error:?}",
        );
    }
}
