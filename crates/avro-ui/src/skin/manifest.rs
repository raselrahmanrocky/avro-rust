//! The vector manifest, parsed and validated (`docs/SKIN_FORMAT.md` §3, §5).
//!
//! One `roxmltree` pass answers three questions before `usvg` ever sees the
//! bytes: is this a skin at all, does every declaration obey the format, and does
//! the artwork do anything a skin may not do. The order matters — a rejected
//! skin must be rejected *before* the renderer, because `usvg` with
//! `resources_dir: None` does not refuse an external `<image href>`, it silently
//! skips it, and "the render succeeded" is then not proof of anything.
//!
//! The parser is total: every attribute the format names is read, every value is
//! checked, and anything the format does not name is an error rather than a
//! warning. A typo in a skin must not silently drop a button, and an author's
//! second-best guess about a rectangle's meaning must not reach the bar.

use std::collections::{HashMap, HashSet};

use roxmltree::{Document, Node};

use crate::skin::{
    AVRO_NAMESPACE, Align, AssetDecl, AssetKind, BUTTON_IDS, ButtonDecl, LabelStyle, Limits, Rect,
    SkinError, State, VAlign,
};

/// The SVG namespace, as the root element must declare it.
const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// Everything a manifest declares, in the form the renderer and the bar want.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Manifest {
    /// The sheet canvas: every declared rect addresses it.
    pub(crate) canvas: (u32, u32),
    /// The bar's logical size.
    pub(crate) bar: (u32, u32),
    /// Every declared picture, in a stable order.
    pub(crate) assets: Vec<AssetDecl>,
    /// Every declared control, in document order.
    pub(crate) buttons: Vec<ButtonDecl>,
    /// The live-text fallback's style.
    pub(crate) label: LabelStyle,
    /// The picker thumbnail's rectangle, when the skin declares one.
    pub(crate) preview: Option<Rect>,
    /// Display name; `None` when absent or empty.
    pub(crate) name: Option<String>,
    /// Designer; `None` when absent or empty.
    pub(crate) designer: Option<String>,
    /// Comment; `None` when absent or empty.
    pub(crate) comment: Option<String>,
}

/// Parses and validates a vector skin's manifest.
///
/// # Errors
///
/// Every rejection in `docs/SKIN_FORMAT.md` §3.6 and §5, as [`SkinError`]: the
/// file is too large, a DTD, malformed XML, no manifest or two of them, a canvas
/// that does not agree with its `viewBox`, an unknown element or attribute, a
/// missing or duplicated id, a rect that is the wrong size or off the canvas, a
/// forbidden element, an external reference, and a `<use>` cycle or chain.
pub(crate) fn parse(bytes: &[u8], limits: &Limits) -> Result<Manifest, SkinError> {
    if bytes.len() > limits.max_bytes {
        return Err(SkinError::TooLarge {
            bytes: bytes.len(),
            limit: limits.max_bytes,
        });
    }
    if find(bytes, b"<!DOCTYPE").is_some() {
        return Err(SkinError::DtdNotAllowed);
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| SkinError::Malformed(String::from("the file is not UTF-8")))?;
    let document = Document::parse_with_options(text, Default::default())
        .map_err(|error| SkinError::Malformed(error.to_string()))?;

    let root = document.root_element();
    if root.tag_name().name() != "svg" || root.tag_name().namespace() != Some(SVG_NAMESPACE) {
        return Err(SkinError::NotASkin);
    }
    check_security(root, limits)?;
    let canvas = canvas_of(root, limits)?;
    manifest_of(find_manifest(root)?, canvas, limits)
}

// ---------------------------------------------------------------- the canvas

/// The root's canvas size, checked against the `viewBox` rule of §3.1.
///
/// A `viewBox` that scales the artwork is refused: every manifest rect is in
/// sheet-canvas pixels, so a document whose `viewBox` is not `0 0 width height`
/// would mean the artwork and the rectangles are on two different grids, and the
/// bar would draw a button somewhere the author never put it.
fn canvas_of(root: Node<'_, '_>, limits: &Limits) -> Result<(u32, u32), SkinError> {
    let width = canvas_length(root, "width")?;
    let height = canvas_length(root, "height")?;
    if width == 0 || height == 0 {
        return Err(SkinError::BadCanvas(String::from(
            "width and height must be at least 1",
        )));
    }
    if width > limits.max_canvas || height > limits.max_canvas {
        return Err(SkinError::BadCanvas(format!(
            "a {width}x{height} canvas is larger than the {}px limit",
            limits.max_canvas,
        )));
    }
    if let Some(view_box) = root.attribute("viewBox") {
        let numbers: Vec<f32> = view_box
            .replace(',', " ")
            .split_whitespace()
            .map(str::parse::<f32>)
            .collect::<Result<_, _>>()
            .map_err(|_| {
                SkinError::BadCanvas(format!("`viewBox=\"{view_box}\"` is not four numbers"))
            })?;
        if numbers.len() != 4 {
            return Err(SkinError::BadCanvas(format!(
                "`viewBox=\"{view_box}\"` is not four numbers",
            )));
        }
        if numbers[0] != 0.0
            || numbers[1] != 0.0
            || numbers[2] != width as f32
            || numbers[3] != height as f32
        {
            return Err(SkinError::BadCanvas(format!(
                "`viewBox=\"{view_box}\"` does not match the {width}x{height} canvas; \
                 a scaling viewBox is not allowed",
            )));
        }
    }
    Ok((width, height))
}

/// A root `width`/`height`, which must be a whole number of pixels.
fn canvas_length(root: Node<'_, '_>, attribute: &'static str) -> Result<u32, SkinError> {
    let raw = root
        .attribute(attribute)
        .ok_or(SkinError::BadCanvas(format!(
            "the root `<svg>` has no `{attribute}`"
        )))?;
    length_value(raw, "svg", attribute)
}

/// A length such as `285` or `285px`, refused when it is not whole pixels.
fn length_value(
    raw: &str,
    element: &'static str,
    attribute: &'static str,
) -> Result<u32, SkinError> {
    let trimmed = raw.trim();
    let digits = trimmed.strip_suffix("px").unwrap_or(trimmed);
    digits
        .parse::<u32>()
        .map_err(|_| SkinError::InvalidAttribute {
            element: String::from(element),
            attribute: String::from(attribute),
            why: format!("`{raw}` is not a whole number of pixels"),
        })
}

// -------------------------------------------------------------- the manifest

/// The one `urn:avro:skin` element inside the root's `<metadata>`.
fn find_manifest<'a, 'input>(root: Node<'a, 'input>) -> Result<Node<'a, 'input>, SkinError> {
    let mut found = Vec::new();
    for metadata in children(root) {
        if metadata.tag_name().name() != "metadata" {
            continue;
        }
        for child in children(metadata) {
            if is_avro(child, "skin") {
                found.push(child);
            }
        }
    }
    match found.len() {
        0 => Err(SkinError::MissingManifest),
        1 => Ok(found[0]),
        _ => Err(SkinError::DuplicateManifest),
    }
}

/// The manifest's declarations, validated.
///
/// `<avro:bar>` is read first even though it may appear anywhere: the buttons'
/// `hit` rectangles are checked against the bar, and a document order in which
/// `<avro:bar>` came last would otherwise fail with a misleading "missing
/// attribute".
fn manifest_of(
    node: Node<'_, '_>,
    canvas: (u32, u32),
    limits: &Limits,
) -> Result<Manifest, SkinError> {
    only_attributes(node, "avro:skin", &["format", "version"])?;
    let format = required(node, "avro:skin", "format")?;
    if format != "svg" {
        return Err(SkinError::UnsupportedVersion(format));
    }
    let version = required(node, "avro:skin", "version")?;
    if version != "1" {
        return Err(SkinError::UnsupportedVersion(version));
    }

    let mut bar_node = None;
    for child in children(node) {
        if is_avro(child, "bar") {
            if bar_node.is_some() {
                return Err(SkinError::DuplicateElement(String::from("avro:bar")));
            }
            bar_node = Some(child);
        } else if child.tag_name().namespace() != Some(AVRO_NAMESPACE) {
            return Err(SkinError::UnknownElement(String::from(
                child.tag_name().name(),
            )));
        }
    }
    let bar_node = bar_node.ok_or(SkinError::MissingAttribute {
        element: "avro:skin",
        attribute: "bar",
    })?;
    let (bar, background) = parse_bar(bar_node, canvas)?;

    let mut buttons: Vec<ButtonDecl> = Vec::new();
    let mut assets: Vec<AssetDecl> = Vec::new();
    if let Some(rect) = background {
        assets.push(AssetDecl {
            id: String::from("background"),
            kind: AssetKind::Background,
            rect,
        });
    }
    let mut label = LabelStyle::default();
    let mut preview: Option<Rect> = None;
    let mut name = None;
    let mut designer = None;
    let mut comment = None;
    let mut seen: HashSet<&'static str> = HashSet::new();
    let mut modes = 0_usize;

    for child in children(node) {
        if !matches!(child.tag_name().namespace(), Some(AVRO_NAMESPACE)) {
            return Err(SkinError::UnknownElement(String::from(
                child.tag_name().name(),
            )));
        }
        match child.tag_name().name() {
            "bar" => {}
            "name" => name = text_of(child)?,
            "designer" => designer = text_of(child)?,
            "comment" => comment = text_of(child)?,
            "button" => {
                let id = button_id(required(child, "avro:button", "id")?)?;
                if id == "keyboard-mode" {
                    return Err(SkinError::WrongKind {
                        id: String::from(id),
                        expected: "avro:mode",
                    });
                }
                if !seen.insert(id) {
                    return Err(SkinError::DuplicateButton(String::from(id)));
                }
                let (decl, states) = parse_button(child, id, canvas, bar)?;
                buttons.push(decl);
                assets.extend(states);
            }
            "mode" => {
                modes += 1;
                if modes > 1 {
                    return Err(SkinError::DuplicateButton(String::from("keyboard-mode")));
                }
                let id = button_id(required(child, "avro:mode", "id")?)?;
                if id != "keyboard-mode" {
                    return Err(SkinError::WrongKind {
                        id: String::from(id),
                        expected: "avro:button",
                    });
                }
                if !seen.insert(id) {
                    return Err(SkinError::DuplicateButton(String::from(id)));
                }
                let (decl, tiles, style) = parse_mode(child, canvas, bar)?;
                buttons.push(decl);
                assets.extend(tiles);
                if let Some(style) = style {
                    label = style;
                }
            }
            "preview" => {
                if preview.is_some() {
                    return Err(SkinError::DuplicateElement(String::from("avro:preview")));
                }
                only_attributes(child, "avro:preview", &["rect"])?;
                let rect = rect_of(child, "avro:preview", "rect", "preview")?;
                check_rect_inside(rect, canvas, "preview")?;
                assets.push(AssetDecl {
                    id: String::from("preview"),
                    kind: AssetKind::Preview,
                    rect,
                });
                preview = Some(rect);
            }
            other => return Err(SkinError::UnknownElement(String::from(other))),
        }
    }

    for id in BUTTON_IDS {
        if !seen.contains(id) {
            return Err(SkinError::MissingButton(String::from(id)));
        }
    }
    if assets.len() > limits.max_assets {
        return Err(SkinError::TooManyAssets {
            declared: assets.len(),
            limit: limits.max_assets,
        });
    }
    Ok(Manifest {
        canvas,
        bar,
        assets,
        buttons,
        label,
        preview,
        name,
        designer,
        comment,
    })
}

/// `avro:bar`: the bar's size and its optional backdrop.
fn parse_bar(
    node: Node<'_, '_>,
    canvas: (u32, u32),
) -> Result<((u32, u32), Option<Rect>), SkinError> {
    only_attributes(node, "avro:bar", &["width", "height"])?;
    let width = integer(node, "avro:bar", "width")?;
    let height = integer(node, "avro:bar", "height")?;
    if width == 0 || height == 0 {
        return Err(SkinError::InvalidAttribute {
            element: String::from("avro:bar"),
            attribute: String::from("width"),
            why: String::from("the bar must be at least 1x1"),
        });
    }
    if width > canvas.0 || height > canvas.1 {
        return Err(SkinError::BadRect {
            what: String::from("bar"),
            why: format!(
                "a {width}x{height} bar does not fit the {}x{} canvas",
                canvas.0, canvas.1,
            ),
        });
    }
    let mut background = None;
    for child in children(node) {
        if !is_avro(child, "background") {
            return Err(SkinError::UnknownElement(String::from(
                child.tag_name().name(),
            )));
        }
        if background.is_some() {
            return Err(SkinError::DuplicateElement(String::from("avro:background")));
        }
        only_attributes(child, "avro:background", &["rect"])?;
        let rect = rect_of(child, "avro:background", "rect", "background")?;
        if rect != Rect::new(0, 0, width, height) {
            return Err(SkinError::BadRect {
                what: String::from("background"),
                why: format!(
                    "it must be `0,0,{width},{height}` (the bar's own rectangle), not \
                     `{},{},{},{}`",
                    rect.x, rect.y, rect.w, rect.h,
                ),
            });
        }
        background = Some(rect);
    }
    Ok(((width, height), background))
}

/// `avro:button`: geometry, hit rect, and the three state pictures.
fn parse_button(
    node: Node<'_, '_>,
    id: &'static str,
    canvas: (u32, u32),
    bar: (u32, u32),
) -> Result<(ButtonDecl, Vec<AssetDecl>), SkinError> {
    only_attributes(
        node,
        "avro:button",
        &["id", "x", "y", "w", "h", "hit", "normal", "over", "down"],
    )?;
    if let Some(child) = children(node).next() {
        return Err(SkinError::UnknownElement(String::from(
            child.tag_name().name(),
        )));
    }
    let (draw, hit) = control_geometry(node, "avro:button", canvas, bar, true)?;
    let states = state_pictures(node, id, draw, canvas)?;
    Ok((
        ButtonDecl {
            id: String::from(id),
            draw,
            hit,
        },
        states,
    ))
}

/// `avro:mode`: geometry, whole tiles, plates, glyph art and the label style.
fn parse_mode(
    node: Node<'_, '_>,
    canvas: (u32, u32),
    bar: (u32, u32),
) -> Result<(ButtonDecl, Vec<AssetDecl>, Option<LabelStyle>), SkinError> {
    only_attributes(node, "avro:mode", &["id", "x", "y", "w", "h"])?;
    let (draw, hit) = control_geometry(node, "avro:mode", canvas, bar, false)?;

    let mut assets = Vec::new();
    let mut label = None;
    let mut tiles: HashSet<(State, String)> = HashSet::new();
    let mut plates: HashSet<State> = HashSet::new();

    for child in children(node) {
        if child.tag_name().namespace() != Some(AVRO_NAMESPACE) {
            return Err(SkinError::UnknownElement(String::from(
                child.tag_name().name(),
            )));
        }
        match child.tag_name().name() {
            "state" => {
                only_attributes(child, "avro:state", &["state", "label", "rect"])?;
                let state = state_of(child, "avro:state")?;
                let text = required(child, "avro:state", "label")?;
                let what = format!("keyboard-mode {}", state.as_str());
                let rect = rect_of(child, "avro:state", "rect", &what)?;
                check_asset_rect(rect, draw, canvas, "keyboard-mode")?;
                if !tiles.insert((state, text.clone())) {
                    return Err(SkinError::DuplicateState {
                        state: String::from(state.as_str()),
                        label: text,
                    });
                }
                assets.push(AssetDecl {
                    id: String::from("keyboard-mode"),
                    kind: AssetKind::Tile {
                        state,
                        label: Some(text),
                    },
                    rect,
                });
            }
            "plate" => {
                only_attributes(child, "avro:plate", &["state", "rect"])?;
                let state = state_of(child, "avro:plate")?;
                let what = format!("keyboard-mode {} plate", state.as_str());
                let rect = rect_of(child, "avro:plate", "rect", &what)?;
                check_asset_rect(rect, draw, canvas, "keyboard-mode")?;
                if !plates.insert(state) {
                    return Err(SkinError::DuplicateState {
                        state: String::from(state.as_str()),
                        label: String::from("plate"),
                    });
                }
                assets.push(AssetDecl {
                    id: String::from("keyboard-mode"),
                    kind: AssetKind::Plate { state },
                    rect,
                });
            }
            "label" => {
                if label.is_some() {
                    return Err(SkinError::DuplicateElement(String::from("avro:label")));
                }
                let (style, glyphs) = parse_label(child, draw, canvas)?;
                assets.extend(glyphs);
                label = Some(style);
            }
            other => return Err(SkinError::UnknownElement(String::from(other))),
        }
    }
    Ok((
        ButtonDecl {
            id: String::from("keyboard-mode"),
            draw,
            hit,
        },
        assets,
        label,
    ))
}

/// `avro:label` and the `avro:glyphs` children it may hold.
fn parse_label(
    node: Node<'_, '_>,
    draw: Rect,
    canvas: (u32, u32),
) -> Result<(LabelStyle, Vec<AssetDecl>), SkinError> {
    only_attributes(
        node,
        "avro:label",
        &["align", "valign", "family", "size", "weight", "color"],
    )?;
    let defaults = LabelStyle::default();
    let align = match node.attribute("align").map(str::trim) {
        None => defaults.align,
        Some("start") => Align::Start,
        Some("center") => Align::Center,
        Some("end") => Align::End,
        Some(other) => {
            return Err(SkinError::InvalidAttribute {
                element: String::from("avro:label"),
                attribute: String::from("align"),
                why: format!("`{other}` is not start, center or end"),
            });
        }
    };
    let valign = match node.attribute("valign").map(str::trim) {
        None => defaults.valign,
        Some("top") => VAlign::Top,
        Some("middle") => VAlign::Middle,
        Some("bottom") => VAlign::Bottom,
        Some(other) => {
            return Err(SkinError::InvalidAttribute {
                element: String::from("avro:label"),
                attribute: String::from("valign"),
                why: format!("`{other}` is not top, middle or bottom"),
            });
        }
    };
    let family = node.attribute("family").map_or_else(
        || defaults.family.clone(),
        |value| String::from(value.trim()),
    );
    let size = match node.attribute("size").map(str::trim) {
        None => defaults.size,
        Some(value) => match value.parse::<f32>() {
            Ok(size) if size > 0.0 && size.is_finite() => size,
            _ => {
                return Err(SkinError::InvalidAttribute {
                    element: String::from("avro:label"),
                    attribute: String::from("size"),
                    why: format!("`{value}` is not a positive number"),
                });
            }
        },
    };
    let weight = match node.attribute("weight").map(str::trim) {
        None => defaults.weight,
        Some(value) => match value.parse::<u16>() {
            Ok(weight) if (100..=900).contains(&weight) => weight,
            _ => {
                return Err(SkinError::InvalidAttribute {
                    element: String::from("avro:label"),
                    attribute: String::from("weight"),
                    why: format!("`{value}` is not a weight from 100 to 900"),
                });
            }
        },
    };
    let color = match node.attribute("color").map(str::trim) {
        None => defaults.color.clone(),
        Some(value) => {
            let bytes = value.as_bytes();
            let is_hex = bytes.len() == 7
                && bytes[0] == b'#'
                && bytes[1..].iter().all(u8::is_ascii_hexdigit);
            if !is_hex {
                return Err(SkinError::InvalidAttribute {
                    element: String::from("avro:label"),
                    attribute: String::from("color"),
                    why: format!("`{value}` is not `#rrggbb`"),
                });
            }
            String::from(value)
        }
    };

    let mut glyphs = Vec::new();
    let mut texts: HashSet<String> = HashSet::new();
    for child in children(node) {
        if !is_avro(child, "glyphs") {
            return Err(SkinError::UnknownElement(String::from(
                child.tag_name().name(),
            )));
        }
        only_attributes(child, "avro:glyphs", &["text", "rect"])?;
        let text = required(child, "avro:glyphs", "text")?;
        if text.is_empty() {
            return Err(SkinError::InvalidAttribute {
                element: String::from("avro:glyphs"),
                attribute: String::from("text"),
                why: String::from("the glyph art must name the string it spells"),
            });
        }
        let what = format!("keyboard-mode {text:?} glyphs");
        let rect = rect_of(child, "avro:glyphs", "rect", &what)?;
        check_asset_rect(rect, draw, canvas, "keyboard-mode")?;
        if !texts.insert(text.clone()) {
            return Err(SkinError::DuplicateState {
                state: String::from("glyphs"),
                label: text,
            });
        }
        glyphs.push(AssetDecl {
            id: String::from("keyboard-mode"),
            kind: AssetKind::Glyphs { text },
            rect,
        });
    }

    Ok((
        LabelStyle {
            align,
            valign,
            family,
            size,
            weight,
            color,
        },
        glyphs,
    ))
}

/// The shared `x`,`y`,`w`,`h` and `hit` of a control.
fn control_geometry(
    node: Node<'_, '_>,
    element: &'static str,
    canvas: (u32, u32),
    bar: (u32, u32),
    allow_hit: bool,
) -> Result<(Rect, Rect), SkinError> {
    let x = integer(node, element, "x")?;
    let y = integer(node, element, "y")?;
    let w = integer(node, element, "w")?;
    let h = integer(node, element, "h")?;
    if w == 0 || h == 0 {
        return Err(SkinError::BadRect {
            what: format!("{element} at {x},{y}"),
            why: String::from("width and height must be at least 1"),
        });
    }
    let draw = Rect::new(x, y, w, h);
    check_rect_inside(draw, canvas, element)?;
    let hit = match node.attribute("hit") {
        Some(_) if !allow_hit => {
            return Err(SkinError::UnknownAttribute(format!("{element} `hit`")));
        }
        None => draw,
        Some(raw) => {
            let hit = parse_rect(raw, &format!("{element} hit"))?;
            if !hit.is_inside(bar.0, bar.1) {
                return Err(SkinError::BadRect {
                    what: format!("{element} hit"),
                    why: format!(
                        "`{},{},{},{}` is not inside the {}x{} bar",
                        hit.x, hit.y, hit.w, hit.h, bar.0, bar.1,
                    ),
                });
            }
            hit
        }
    };
    Ok((draw, hit))
}

/// The `normal`/`over`/`down` pictures of a button.
fn state_pictures(
    node: Node<'_, '_>,
    id: &'static str,
    draw: Rect,
    canvas: (u32, u32),
) -> Result<Vec<AssetDecl>, SkinError> {
    let mut assets = Vec::new();
    for state in [State::Normal, State::Over, State::Down] {
        let attribute = state.as_str();
        let Some(raw) = node.attribute(attribute) else {
            if state == State::Normal {
                return Err(SkinError::MissingNormal(String::from(id)));
            }
            continue;
        };
        let rect = parse_rect(raw, &format!("{id} {attribute}"))?;
        check_asset_rect(rect, draw, canvas, id)?;
        assets.push(AssetDecl {
            id: String::from(id),
            kind: AssetKind::Tile { state, label: None },
            rect,
        });
    }
    Ok(assets)
}

// ------------------------------------------------------------------- helpers

/// The element children of `node`.
fn children<'a, 'input>(node: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    node.children().filter(Node::is_element)
}

/// Whether `node` is `local` in the skin namespace.
fn is_avro(node: Node<'_, '_>, local: &str) -> bool {
    node.tag_name().name() == local && node.tag_name().namespace() == Some(AVRO_NAMESPACE)
}

/// Refuses any attribute on a manifest element that the format does not name.
fn only_attributes(
    node: Node<'_, '_>,
    element: &'static str,
    allowed: &[&str],
) -> Result<(), SkinError> {
    for attribute in node.attributes() {
        if !allowed.contains(&attribute.name()) {
            return Err(SkinError::UnknownAttribute(format!(
                "{element} `{}`",
                attribute.name(),
            )));
        }
    }
    Ok(())
}

/// A required attribute's trimmed value.
fn required(
    node: Node<'_, '_>,
    element: &'static str,
    attribute: &'static str,
) -> Result<String, SkinError> {
    node.attribute(attribute)
        .map(|value| String::from(value.trim()))
        .ok_or(SkinError::MissingAttribute { element, attribute })
}

/// A required integer attribute.
fn integer(
    node: Node<'_, '_>,
    element: &'static str,
    attribute: &'static str,
) -> Result<u32, SkinError> {
    let raw = required(node, element, attribute)?;
    raw.parse::<u32>().map_err(|_| SkinError::InvalidAttribute {
        element: String::from(element),
        attribute: String::from(attribute),
        why: format!("`{raw}` is not a whole number"),
    })
}

/// The `state` attribute of a mode element.
fn state_of(node: Node<'_, '_>, element: &'static str) -> Result<State, SkinError> {
    let raw = required(node, element, "state")?;
    State::parse(&raw).ok_or(SkinError::BadState(raw))
}

/// A `rect` attribute.
fn rect_of(
    node: Node<'_, '_>,
    element: &'static str,
    attribute: &'static str,
    what: &str,
) -> Result<Rect, SkinError> {
    let raw = required(node, element, attribute)?;
    parse_rect(&raw, what)
}

/// `x,y,w,h`, in sheet-canvas pixels.
fn parse_rect(raw: &str, what: &str) -> Result<Rect, SkinError> {
    let parts: Vec<&str> = raw.split(',').map(str::trim).collect();
    if parts.len() != 4 {
        return Err(SkinError::BadRect {
            what: String::from(what),
            why: format!("`{raw}` is not `x,y,w,h`"),
        });
    }
    let mut numbers = [0_u32; 4];
    for (slot, part) in numbers.iter_mut().zip(&parts) {
        *slot = part.parse::<u32>().map_err(|_| SkinError::BadRect {
            what: String::from(what),
            why: format!("`{part}` is not a whole number"),
        })?;
    }
    if numbers[2] == 0 || numbers[3] == 0 {
        return Err(SkinError::BadRect {
            what: String::from(what),
            why: String::from("width and height must be at least 1"),
        });
    }
    Ok(Rect::new(numbers[0], numbers[1], numbers[2], numbers[3]))
}

/// A declared picture must be exactly the control's size, and on the canvas.
fn check_asset_rect(rect: Rect, draw: Rect, canvas: (u32, u32), id: &str) -> Result<(), SkinError> {
    if !rect.has_size(draw.w, draw.h) {
        return Err(SkinError::BadRect {
            what: format!("{id} asset"),
            why: format!(
                "`{},{},{},{}` is not the control's {}x{} size",
                rect.x, rect.y, rect.w, rect.h, draw.w, draw.h,
            ),
        });
    }
    check_rect_inside(rect, canvas, id)
}

/// A rectangle must lie inside the canvas.
fn check_rect_inside(rect: Rect, canvas: (u32, u32), what: &str) -> Result<(), SkinError> {
    if !rect.is_inside(canvas.0, canvas.1) {
        return Err(SkinError::BadRect {
            what: String::from(what),
            why: format!(
                "`{},{},{},{}` is not inside the {}x{} canvas",
                rect.x, rect.y, rect.w, rect.h, canvas.0, canvas.1,
            ),
        });
    }
    Ok(())
}

/// A button id, checked against the format's fixed nine.
fn button_id(raw: String) -> Result<&'static str, SkinError> {
    BUTTON_IDS
        .iter()
        .copied()
        .find(|id| *id == raw)
        .ok_or(SkinError::UnknownButton(raw))
}

/// A text element's trimmed content, `None` when absent or empty.
fn text_of(node: Node<'_, '_>) -> Result<Option<String>, SkinError> {
    only_attributes(node, "text", &[])?;
    let text = node.text().unwrap_or_default().trim();
    Ok((!text.is_empty()).then(|| String::from(text)))
}

// ------------------------------------------------------------------ security

/// The only SVG elements a skin may draw with.
///
/// A whitelist, not a blacklist. `usvg` 0.47 links `simplecss`, so a `<style>`
/// element is applied and can override presentation attributes while a
/// blacklist-style pass reports success; a blacklist can only ever name the
/// elements one person thought of, and `<feImage href="file:///...">` is not an
/// `<image>`. This list is exactly what `trace` emits — paths, rectangles,
/// gradients — plus the containers a hand-authored bar needs, so nothing an
/// honest skin uses is lost and every vector that could smuggle in a resource, a
/// script or a second text run dies in one place.
const ALLOWED_ELEMENTS: [&str; 19] = [
    "svg",
    "g",
    "defs",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "linearGradient",
    "radialGradient",
    "stop",
    "use",
    "clipPath",
    "mask",
    "title",
    "desc",
    "metadata",
];

/// Everything a skin may not contain, checked before `usvg` reads it.
///
/// This is not redundant with `usvg`'s own limits. With `raster-images` off
/// (which `default-features = false` guarantees), `usvg` *skips* an `<image>`
/// and logs a line nobody reads, so a raster reference would render
/// "successfully" with a hole in it; a nested inline SVG is rendered by a path
/// that does not need that feature and allocates a full output-size pixmap; and
/// `<text>` would put a second label in the artwork that no manifest describes.
/// All of them are refusals here, with sentences of their own.
///
/// The depth check lives here too: `usvg` builds its tree by recursion, so a
/// document nested a hundred thousand deep is a stack overflow, and it must be
/// refused before the renderer is handed the bytes.
fn check_security(root: Node<'_, '_>, limits: &Limits) -> Result<(), SkinError> {
    let mut ids: HashMap<String, Node<'_, '_>> = HashMap::new();
    for node in root.descendants().filter(Node::is_element) {
        // The manifest's own elements are not SVG and are validated elsewhere;
        // foreign metadata (`<rdf:RDF>`) is ignored by every renderer.
        if node.tag_name().namespace() != Some(SVG_NAMESPACE) {
            continue;
        }
        let name = node.tag_name().name();
        if name == "image" {
            return Err(SkinError::RasterNotAllowed);
        }
        if !ALLOWED_ELEMENTS.contains(&name) {
            return Err(SkinError::ForbiddenElement(String::from(name)));
        }
        // The document node is the first ancestor, so the root element is at
        // depth 2; the limit is about how far the renderer may recurse.
        let depth = node.ancestors().count();
        if depth > limits.max_depth {
            return Err(SkinError::NestingTooDeep {
                element: String::from(name),
                depth,
                limit: limits.max_depth,
            });
        }
        if let Some(id) = node.attribute("id") {
            ids.entry(String::from(id)).or_insert(node);
        }
    }
    check_uses(root, &ids, limits)
}

/// The `href` of an element, whether or not it is written `xlink:href`.
fn href_of(node: Node<'_, '_>) -> Option<String> {
    node.attributes()
        .find(|attribute| attribute.name() == "href")
        .map(|attribute| String::from(attribute.value()))
}

/// Every `<use>` chain: no external target, no cycle, no depth over the limit.
fn check_uses(
    root: Node<'_, '_>,
    ids: &HashMap<String, Node<'_, '_>>,
    limits: &Limits,
) -> Result<(), SkinError> {
    let mut memo: HashMap<String, usize> = HashMap::new();
    let mut stack: Vec<String> = Vec::new();
    for node in root
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "use")
    {
        use_depth(node, ids, &mut memo, &mut stack, limits)?;
    }
    Ok(())
}

/// The length of the `<use>` chain that starts at `node`, bounded by the limit.
///
/// Memoised per target id, so a fan-out that references the same group a hundred
/// times is expanded once. `stack` is the path being followed, which is what
/// turns a reference that comes back to where it started into an error instead
/// of a hang.
fn use_depth(
    node: Node<'_, '_>,
    ids: &HashMap<String, Node<'_, '_>>,
    memo: &mut HashMap<String, usize>,
    stack: &mut Vec<String>,
    limits: &Limits,
) -> Result<usize, SkinError> {
    let Some(href) = href_of(node) else {
        return Ok(0);
    };
    let href = href.trim();
    let Some(id) = href.strip_prefix('#') else {
        return Err(SkinError::ExternalReference(String::from(href)));
    };
    let Some(target) = ids.get(id).copied() else {
        // A dangling reference renders nothing; it is not a chain to bound.
        return Ok(1);
    };
    if let Some(inner) = memo.get(id) {
        return Ok(1 + inner);
    }
    if stack.iter().any(|seen| seen == id) {
        return Err(SkinError::CyclicReference(String::from(id)));
    }
    stack.push(String::from(id));
    let mut inner = 0;
    if target.is_element() && target.tag_name().name() == "use" {
        inner = inner.max(use_depth(target, ids, memo, stack, limits)?);
    }
    for child in target.descendants() {
        if child.is_element() && child.tag_name().name() == "use" {
            inner = inner.max(use_depth(child, ids, memo, stack, limits)?);
        }
    }
    stack.pop();
    let depth = 1 + inner;
    if depth > limits.max_use_depth {
        return Err(SkinError::UseTooDeep {
            depth,
            limit: limits.max_use_depth,
        });
    }
    memo.insert(String::from(id), inner);
    Ok(depth)
}

/// The first index of `needle` in `haystack`.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::{AssetKind, LabelStyle};

    /// A complete, valid skin. Every test starts from this and changes one thing,
    /// so a failure names the rule that was broken rather than the fixture.
    fn valid() -> String {
        String::from(
            r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:avro="urn:avro:skin"
     width="128" height="64" viewBox="0 0 128 64">
  <metadata>
    <avro:skin format="svg" version="1">
      <avro:name><![CDATA[Test]]></avro:name>
      <avro:designer>Me</avro:designer>
      <avro:comment></avro:comment>
      <avro:bar width="32" height="16">
        <avro:background rect="0,0,32,16"/>
      </avro:bar>
      <avro:button id="avro-icon" x="0" y="0" w="8" h="8" hit="0,0,12,16" normal="8,0,8,8"/>
      <avro:button id="keyboard-layout" x="8" y="0" w="8" h="8" normal="16,0,8,8"/>
      <avro:button id="layout-viewer" x="16" y="0" w="8" h="8" normal="24,0,8,8"/>
      <avro:button id="avro-mouse" x="24" y="0" w="8" h="8" normal="32,0,8,8"/>
      <avro:button id="tools" x="0" y="8" w="8" h="8" normal="40,0,8,8"/>
      <avro:button id="web" x="8" y="8" w="8" h="8" normal="48,0,8,8"/>
      <avro:button id="help" x="16" y="8" w="8" h="8" normal="56,0,8,8"/>
      <avro:button id="exit" x="24" y="8" w="8" h="8" normal="64,0,8,8"/>
      <avro:mode id="keyboard-mode" x="0" y="8" w="8" h="8">
        <avro:state state="normal" label="English" rect="72,0,8,8"/>
        <avro:state state="over" label="English" rect="80,0,8,8"/>
        <avro:state state="down" label="English" rect="88,0,8,8"/>
        <avro:state state="normal" label="বাংলা" rect="96,0,8,8"/>
        <avro:plate state="over" rect="104,0,8,8"/>
      <avro:label align="start" valign="bottom" family="Segoe UI" size="9" weight="400" color="#112233">
          <avro:glyphs text="English" rect="112,0,8,8"/>
        </avro:label>
      </avro:mode>
      <avro:preview rect="0,16,32,16"/>
    </avro:skin>
  </metadata>
</svg>"##,
        )
    }

    fn parse_ok(source: &str) -> Manifest {
        parse(source.as_bytes(), &Limits::default()).expect("the fixture is a valid skin")
    }

    fn parse_err(source: &str) -> SkinError {
        parse(source.as_bytes(), &Limits::default()).expect_err("the fixture must be rejected")
    }

    #[test]
    fn a_valid_manifest_is_read_completely() {
        let manifest = parse_ok(&valid());
        assert_eq!(manifest.canvas, (128, 64));
        assert_eq!(manifest.bar, (32, 16));
        assert_eq!(manifest.buttons.len(), 9);
        assert_eq!(manifest.name.as_deref(), Some("Test"));
        assert_eq!(manifest.designer.as_deref(), Some("Me"));
        assert_eq!(manifest.comment, None, "an empty comment is no comment");
        assert_eq!(manifest.preview, Some(Rect::new(0, 16, 32, 16)));

        let background = manifest
            .assets
            .iter()
            .find(|asset| asset.kind == AssetKind::Background)
            .expect("the backdrop is an asset");
        assert_eq!(background.rect, Rect::new(0, 0, 32, 16));
        let tiles = manifest
            .assets
            .iter()
            .filter(|asset| matches!(asset.kind, AssetKind::Tile { .. }))
            .count();
        assert_eq!(tiles, 8 + 4, "eight controls plus four mode tiles");
        assert_eq!(
            manifest
                .assets
                .iter()
                .filter(|asset| matches!(asset.kind, AssetKind::Plate { .. }))
                .count(),
            1,
        );
        assert_eq!(
            manifest
                .assets
                .iter()
                .filter(|asset| matches!(asset.kind, AssetKind::Glyphs { .. }))
                .count(),
            1,
        );
    }

    #[test]
    fn the_label_style_is_read_when_present_and_defaulted_when_absent() {
        let custom = parse_ok(&valid());
        assert_eq!(custom.label.align, Align::Start);
        assert_eq!(custom.label.valign, VAlign::Bottom);
        assert_eq!(custom.label.family, "Segoe UI");
        assert_eq!(custom.label.size, 9.0);
        assert_eq!(custom.label.weight, 400);
        assert_eq!(custom.label.color, "#112233");

        let source = valid().replace(
            r##"<avro:label align="start" valign="bottom" family="Segoe UI" size="9" weight="400" color="#112233">"##,
            "<avro:label>",
        );
        assert_eq!(parse_ok(&source).label, LabelStyle::default());
    }

    #[test]
    fn a_hit_rect_defaults_to_the_draw_rect() {
        let manifest = parse_ok(&valid());
        let icon = manifest
            .buttons
            .iter()
            .find(|button| button.id == "avro-icon")
            .expect("avro-icon is declared");
        assert_eq!(icon.draw, Rect::new(0, 0, 8, 8));
        assert_eq!(
            icon.hit,
            Rect::new(0, 0, 12, 16),
            "the 36px gutter is skin data, in miniature",
        );
        let tools = manifest
            .buttons
            .iter()
            .find(|button| button.id == "tools")
            .expect("tools is declared");
        assert_eq!(tools.hit, tools.draw, "no hit means the draw rect");
    }

    #[test]
    fn a_dtd_is_refused_before_parsing() {
        let source = valid().replace(
            "<svg xmlns",
            r#"<!DOCTYPE svg SYSTEM "svg10.dtd"><svg xmlns"#,
        );
        assert_eq!(parse_err(&source), SkinError::DtdNotAllowed);
    }

    #[test]
    fn a_missing_or_duplicated_manifest_is_named() {
        // Renaming the manifest out of the skin namespace leaves an SVG with no
        // manifest at all, which is "this is not a skin", not "this is broken".
        let missing = valid()
            .replace("<avro:skin format", "<avro:other format")
            .replace("</avro:skin>", "</avro:other>");
        assert_eq!(parse_err(&missing), SkinError::MissingManifest);

        // A second `<avro:skin>` next to the first.
        let duplicated = valid().replace(
            "<avro:skin format=\"svg\" version=\"1\">",
            "<avro:skin format=\"svg\" version=\"1\"/><avro:skin format=\"svg\" version=\"1\">",
        );
        assert_eq!(parse_err(&duplicated), SkinError::DuplicateManifest);
    }

    #[test]
    fn the_manifest_version_is_checked() {
        let wrong_format = valid().replace(r#"format="svg""#, r#"format="bitmap""#);
        assert_eq!(
            parse_err(&wrong_format),
            SkinError::UnsupportedVersion(String::from("bitmap")),
        );
        let wrong_version = valid().replace(r#"version="1""#, r#"version="2""#);
        assert_eq!(
            parse_err(&wrong_version),
            SkinError::UnsupportedVersion(String::from("2")),
        );
        let missing_version = valid().replace(r#" version="1""#, "");
        assert_eq!(
            parse_err(&missing_version),
            SkinError::MissingAttribute {
                element: "avro:skin",
                attribute: "version",
            },
        );
    }

    #[test]
    fn a_canvas_that_does_not_agree_with_its_viewbox_is_refused() {
        // The manifest's rects are sheet-canvas pixels; a scaling viewBox would
        // put the artwork and the rects on two different grids.
        let scaled = valid().replace(r#"viewBox="0 0 128 64""#, r#"viewBox="0 0 64 32""#);
        assert!(matches!(parse_err(&scaled), SkinError::BadCanvas(_)));

        let no_size = valid().replace(r#"width="128" height="64""#, "");
        assert!(matches!(parse_err(&no_size), SkinError::BadCanvas(_)));

        let too_big = valid().replace(r#"width="128""#, r#"width="5000""#);
        assert!(matches!(parse_err(&too_big), SkinError::BadCanvas(_)));

        let units = valid().replace(r#"width="128""#, r#"width="128mm""#);
        assert!(matches!(
            parse_err(&units),
            SkinError::InvalidAttribute { .. }
        ));
    }

    #[test]
    fn a_rect_must_be_the_control_size_and_on_the_canvas() {
        let wrong_size = valid().replace(r#"normal="24,0,8,8""#, r#"normal="24,0,7,8""#);
        assert!(matches!(parse_err(&wrong_size), SkinError::BadRect { .. }));

        let off_canvas = valid().replace(r#"normal="64,0,8,8""#, r#"normal="124,0,8,8""#);
        assert!(matches!(parse_err(&off_canvas), SkinError::BadRect { .. }));

        let zero = valid().replace(r#"normal="40,0,8,8""#, r#"normal="40,0,0,8""#);
        assert!(matches!(parse_err(&zero), SkinError::BadRect { .. }));
    }

    #[test]
    fn the_backdrop_must_be_the_bars_own_rectangle() {
        let wrong = valid().replace(r#"rect="0,0,32,16"/>"#, r#"rect="1,0,32,16"/>"#);
        assert!(matches!(parse_err(&wrong), SkinError::BadRect { .. }));
        let absent = valid().replace(r#"<avro:background rect="0,0,32,16"/>"#, "");
        let manifest = parse_ok(&absent);
        assert!(
            !manifest
                .assets
                .iter()
                .any(|asset| asset.kind == AssetKind::Background),
            "an absent backdrop is transparent, not an error",
        );
    }

    #[test]
    fn a_hit_rect_must_be_inside_the_bar() {
        let outside = valid().replace(r#"hit="0,0,12,16""#, r#"hit="0,0,40,16""#);
        assert!(matches!(parse_err(&outside), SkinError::BadRect { .. }));
    }

    #[test]
    fn every_id_appears_exactly_once() {
        let duplicate = valid().replace(r#"id="web""#, r#"id="help""#);
        assert_eq!(
            parse_err(&duplicate),
            SkinError::DuplicateButton(String::from("help")),
        );
        let unknown = valid().replace(r#"id="web""#, r#"id="bogus""#);
        assert_eq!(
            parse_err(&unknown),
            SkinError::UnknownButton(String::from("bogus")),
        );
        let missing = valid().replace(
            r#"<avro:button id="help""#,
            r#"<avro:button id="help-removed""#,
        );
        assert_eq!(
            parse_err(&missing),
            SkinError::UnknownButton(String::from("help-removed")),
            "an id outside the nine is refused before the missing one is noticed",
        );
    }

    #[test]
    fn the_mode_is_the_only_mode_and_the_eight_are_buttons() {
        let mode_as_button = valid().replace(r#"id="avro-icon""#, r#"id="keyboard-mode""#);
        assert_eq!(
            parse_err(&mode_as_button),
            SkinError::WrongKind {
                id: String::from("keyboard-mode"),
                expected: "avro:mode",
            },
        );
        let button_as_mode = valid().replace(
            r#"<avro:mode id="keyboard-mode""#,
            r#"<avro:mode id="tools""#,
        );
        assert_eq!(
            parse_err(&button_as_mode),
            SkinError::WrongKind {
                id: String::from("tools"),
                expected: "avro:button",
            },
        );
    }

    #[test]
    fn a_button_without_normal_art_has_nothing_to_draw() {
        let source = valid().replace(r#"normal="24,0,8,8""#, r#"over="24,0,8,8""#);
        assert_eq!(
            parse_err(&source),
            SkinError::MissingNormal(String::from("layout-viewer")),
        );
    }

    #[test]
    fn a_mode_state_must_be_a_known_state_and_appear_once() {
        let bad = valid().replace(
            r#"state="over" label="English""#,
            r#"state="hover" label="English""#,
        );
        assert_eq!(parse_err(&bad), SkinError::BadState(String::from("hover")));

        let duplicate = valid().replace(
            r#"<avro:state state="over" label="English" rect="80,0,8,8"/>"#,
            r#"<avro:state state="normal" label="English" rect="80,0,8,8"/>"#,
        );
        assert_eq!(
            parse_err(&duplicate),
            SkinError::DuplicateState {
                state: String::from("normal"),
                label: String::from("English"),
            },
        );
    }

    #[test]
    fn the_label_attributes_are_a_closed_vocabulary() {
        let bad_align = valid().replace(r#"align="start""#, r#"align="left""#);
        assert!(matches!(
            parse_err(&bad_align),
            SkinError::InvalidAttribute { .. }
        ));
        let bad_color = valid().replace(r##"color="#112233""##, r##"color="blue""##);
        assert!(matches!(
            parse_err(&bad_color),
            SkinError::InvalidAttribute { .. }
        ));
        let bad_weight = valid().replace(r#"weight="400""#, r#"weight="950""#);
        assert!(matches!(
            parse_err(&bad_weight),
            SkinError::InvalidAttribute { .. }
        ));
    }

    #[test]
    fn unknown_elements_and_attributes_are_errors() {
        let element = valid().replace(
            r#"<avro:preview rect="0,16,32,16"/>"#,
            r#"<avro:preview rect="0,16,32,16"/><avro:typo/>"#,
        );
        assert_eq!(
            parse_err(&element),
            SkinError::UnknownElement(String::from("typo")),
        );
        let attribute = valid().replace(
            r#"id="web" x="8" y="8""#,
            r#"id="web" x="8" y="8" rotation="90""#,
        );
        assert_eq!(
            parse_err(&attribute),
            SkinError::UnknownAttribute(String::from("avro:button `rotation`")),
        );
        let misplaced = valid().replace(
            r#"<avro:preview rect="0,16,32,16"/>"#,
            r#"<preview rect="0,16,32,16"/>"#,
        );
        // A `<preview>` without the skin namespace is an SVG element, and the
        // artwork whitelist runs first, so it is refused as foreign artwork
        // rather than as a misspelled manifest child. Either way it is named.
        assert_eq!(
            parse_err(&misplaced),
            SkinError::ForbiddenElement(String::from("preview")),
        );
    }

    #[test]
    fn the_artwork_vocabulary_is_a_whitelist() {
        // Every one of these would be accepted by a blacklist that named
        // `<script>` and `<text>`; the whitelist refuses all of them, and each
        // dies with the same named error.
        for (element, name) in [
            (r#"<script>alert(1)</script>"#, "script"),
            (r#"<text x="0" y="0">English</text>"#, "text"),
            (r#"<tspan>English</tspan>"#, "tspan"),
            (r#"<foreignObject width="1" height="1"/>"#, "foreignObject"),
            (r#"<style>rect { fill: red }</style>"#, "style"),
            (
                r#"<filter id="f"><feImage href="file:///C:/x"/></filter>"#,
                "filter",
            ),
            (r#"<marker id="m"/>"#, "marker"),
            (r#"<animate attributeName="x"/>"#, "animate"),
            (r#"<symbol id="s"/>"#, "symbol"),
            (r#"<pattern id="p"/>"#, "pattern"),
            (r#"<switch/>"#, "switch"),
        ] {
            let source = valid().replace("</svg>", &format!("{element}</svg>"));
            assert_eq!(
                parse_err(&source),
                SkinError::ForbiddenElement(String::from(name)),
                "`<{name}>` must be refused",
            );
        }
    }

    #[test]
    fn everything_the_whitelist_allows_is_accepted() {
        // The other half of a whitelist: it must not refuse honest artwork.
        let art = r##"<defs>
      <linearGradient id="g" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0" stop-color="#ffffff"/>
        <stop offset="1" stop-color="#000000"/>
      </linearGradient>
      <radialGradient id="r"><stop offset="1" stop-color="#ff0000"/></radialGradient>
      <clipPath id="c"><rect x="0" y="0" width="16" height="16"/></clipPath>
      <mask id="m"><rect x="0" y="0" width="16" height="16" fill="#fff"/></mask>
    </defs>
    <g clip-path="url(#c)">
      <path d="M0 0 L16 16" stroke="#000"/>
      <rect x="0" y="0" width="16" height="16" fill="url(#g)"/>
      <circle cx="8" cy="8" r="4"/>
      <ellipse cx="8" cy="8" rx="4" ry="2"/>
      <line x1="0" y1="0" x2="16" y2="16"/>
      <polyline points="0,0 8,8"/>
      <polygon points="0,0 8,0 8,8"/>
      <use href="#g"/>
    </g>
    <title>Test</title>
    <desc>A fixture</desc>"##;
        assert!(
            parse(
                valid()
                    .replace("</svg>", &format!("{art}</svg>"))
                    .as_bytes(),
                &Limits::default()
            )
            .is_ok()
        );
    }

    #[test]
    fn nesting_is_bounded() {
        let deep = |depth: usize| {
            let mut open = String::new();
            for _ in 0..depth {
                open.push_str("<g>");
            }
            let mut close = String::new();
            for _ in 0..depth {
                close.push_str("</g>");
            }
            valid().replace("</svg>", &format!("{open}{close}</svg>"))
        };
        assert!(parse(deep(30).as_bytes(), &Limits::default()).is_ok());
        let error = parse_err(&deep(200));
        assert!(
            matches!(&error, SkinError::NestingTooDeep { element, depth, limit }
                if element == "g" && *depth > *limit),
            "{error:?}",
        );
    }

    #[test]
    fn every_image_element_is_refused() {
        // Not "an external image is refused": *every* `<image>` is, `data:` URIs
        // included. `raster-images` is off, so `usvg` would skip an inlined PNG
        // with a log line nobody reads; a nested inline SVG would still render,
        // through a path that allocates a full output-size pixmap. Version 1 has
        // no raster content, and saying so once is what makes the rule
        // checkable.
        for href in [
            String::from(r#"href="file:///C:/Windows/winlogon.exe""#),
            String::from(r#"href="art/logo.png""#),
            String::from(r#"href="data:image/png;base64,iVBORw0KGgo=""#),
            String::from(r##"href="#fragment""##),
            String::new(),
        ] {
            let element = if href.is_empty() {
                String::from(r#"<image width="8" height="8"/>"#)
            } else {
                format!(r#"<image {href} width="8" height="8"/>"#)
            };
            let source = valid().replace("</svg>", &format!("{element}</svg>"));
            assert_eq!(parse_err(&source), SkinError::RasterNotAllowed, "`{href}`",);
        }
    }

    #[test]
    fn a_use_cycle_is_refused_rather_than_followed() {
        let cyclic = valid().replace("</svg>", r##"<g id="loop"><use href="#loop"/></g></svg>"##);
        assert_eq!(
            parse_err(&cyclic),
            SkinError::CyclicReference(String::from("loop")),
        );
    }

    #[test]
    fn a_use_chain_is_bounded_by_the_limit() {
        let chain = valid().replace(
            "</svg>",
            r##"<g id="one"><use href="#two"/></g>
<g id="two"><use href="#three"/></g>
<g id="three"/></svg>"##,
        );
        assert!(
            parse(chain.as_bytes(), &Limits::default()).is_ok(),
            "three links are inside the default depth",
        );
        let tight = Limits {
            max_use_depth: 1,
            ..Limits::default()
        };
        let error = parse(chain.as_bytes(), &tight).expect_err("too deep for this limit");
        assert!(
            matches!(error, SkinError::UseTooDeep { depth, limit } if depth > limit),
            "{error:?}",
        );
    }

    #[test]
    fn the_limits_are_enforced_and_injectable() {
        let many = Limits {
            max_assets: 2,
            ..Limits::default()
        };
        assert!(matches!(
            parse(valid().as_bytes(), &many),
            Err(SkinError::TooManyAssets { .. })
        ));

        let small = Limits {
            max_canvas: 16,
            ..Limits::default()
        };
        assert!(matches!(
            parse(valid().as_bytes(), &small),
            Err(SkinError::BadCanvas(_))
        ));

        let tiny = Limits {
            max_bytes: 64,
            ..Limits::default()
        };
        assert!(matches!(
            parse(valid().as_bytes(), &tiny),
            Err(SkinError::TooLarge { .. })
        ));
    }

    #[test]
    fn a_document_that_is_not_a_skin_is_named_as_such() {
        assert_eq!(
            parse(b"<Layout/>", &Limits::default()),
            Err(SkinError::NotASkin),
        );
        assert!(matches!(
            parse(b"not xml", &Limits::default()),
            Err(SkinError::Malformed(_))
        ));
    }
}
