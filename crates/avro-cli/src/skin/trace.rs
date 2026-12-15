//! `avro-cli skin trace` — the exact-parity bridge (`docs/SKIN_FORMAT.md` §8.4).
//!
//! A legacy v5 skin is pixels; a vector skin is artwork. The bridge between them
//! is honest only if it is a trace: every run of identical pixels becomes a
//! subpath, so the vector file draws the same pixels at 1× and no artist had to
//! guess anything. `skin diff` is what proves it, and `check` refuses a hole.
//!
//! **The trade-off, stated plainly:** traced skins are bit-exact at 1× and scale
//! cleanly, but they are pictures of pictures — thousands of paths and no layers
//! an author wants to edit. The size is not even predictable: measured on the
//! twelve shipped skins, a traced `Avro Flat` file is 0.4× its BMP (large flat
//! areas merge into a few runs) while `Avro Vista` is 4.8× its own. Tracing is a
//! compatibility bridge, **not a size win**, and hand-authored skins remain the
//! direction of travel.

use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

use avro_ui::skin::{Assets, ButtonDecl, LegacySkin, Limits, RgbaImage, State};

use super::write::{self, Cell};
use super::{out_and_force, read_file, write_new};

/// One picture on its way into the sheet.
struct Traced {
    id: String,
    state: State,
    label: Option<String>,
    image: RgbaImage,
}

/// `avro-cli skin trace <legacy.avroskin> -o <file.avroskin> [--force]`.
pub(super) fn run(args: &[String]) -> Result<ExitCode, String> {
    let (out, force, positional) = out_and_force(args)?;
    let [input] = positional.as_slice() else {
        return Err(String::from(
            "`skin trace` needs one legacy skin and `-o <file>`",
        ));
    };
    let out = out.ok_or_else(|| String::from("`-o <file.avroskin>` is required"))?;

    let bytes = read_file(Path::new(input))?;
    let limits = Limits::default();
    let skin = match avro_ui::skin::load_any(&bytes, &limits) {
        Ok(Assets::Legacy(skin)) => skin,
        Ok(Assets::Vector(_)) => {
            return Err(format!(
                "`{input}` is already a vector skin; `trace` converts the legacy format only",
            ));
        }
        Err(error) => return Err(format!("{input}: {error}")),
    };

    let pictures = collect(&skin);
    let document = build(&skin, &pictures)?;
    write_new(Path::new(&out), document.as_bytes(), force)?;

    let runs: usize = pictures
        .iter()
        .map(|picture| {
            write::runs(&picture.image)
                .iter()
                .map(|(_, list)| list.len())
                .sum::<usize>()
        })
        .sum();
    println!("avro-cli skin trace");
    println!("  input:  {input}");
    println!("  output: {out}");
    println!("  bar:    {}x{}", skin.bar.0, skin.bar.1);
    println!("  pictures: {}", pictures.len());
    println!("  merged runs: {runs}");
    println!("  bytes:  {}", document.len());
    Ok(ExitCode::SUCCESS)
}

/// Every picture of the legacy skin, in the format's canonical order.
///
/// The order is the sheet's layout, so it is also the order the manifest uses: a
/// change here changes every traced file's coordinates, which is why it is
/// spelled out rather than left to the map's iteration order.
fn collect(skin: &LegacySkin) -> Vec<Traced> {
    let mut pictures: Vec<Traced> = Vec::new();
    let background = skin.images().find(|(id, state, label, _)| {
        id.as_str() == "background" && *state == State::Normal && label.is_none()
    });
    if let Some((id, state, label, image)) = background {
        pictures.push(Traced {
            id: id.clone(),
            state,
            label: label.map(String::from),
            image: image.clone(),
        });
    }
    for button in &skin.buttons {
        for state in [State::Normal, State::Over, State::Down] {
            let found: Vec<_> = skin
                .images()
                .filter(|(id, at, _, _)| id.as_str() == button.id && *at == state)
                .collect();
            for (id, at, label, image) in found {
                pictures.push(Traced {
                    id: id.clone(),
                    state: at,
                    label: label.map(String::from),
                    image: image.clone(),
                });
            }
        }
    }
    // The preview is a field of the reader, not one of its images, so it is
    // pushed from the field: missing it costs a whole sheet row and the
    // `<avro:preview>` the manifest should have carried.
    if let Some(preview) = &skin.preview {
        pictures.push(Traced {
            id: String::from("preview"),
            state: State::Normal,
            label: None,
            image: preview.clone(),
        });
    }
    // The legacy reader keeps its pictures in a hash map, so the order above is
    // not stable between runs: two mode tiles for the same state come back in
    // whatever order the map feels like. Sorting here is what makes the traced
    // file a pure function of the input — "trace twice and compare the bytes" is
    // the determinism test, and it must not depend on a hash seed.
    pictures.sort_by_key(rank);
    pictures
}

/// The sheet's canonical order: background, the nine controls, preview.
fn rank(picture: &Traced) -> (usize, u8, usize, String) {
    let id = match picture.id.as_str() {
        "background" => 0,
        "preview" => usize::MAX,
        other => avro_ui::skin::BUTTON_IDS
            .iter()
            .position(|id| *id == other)
            .map_or(usize::MAX - 1, |at| at + 1),
    };
    let state = match picture.state {
        State::Normal => 0,
        State::Over => 1,
        State::Down => 2,
    };
    let label = picture.label.as_deref().map_or(0, |text| {
        ["English", "বাংলা"]
            .iter()
            .position(|known| *known == text)
            .map_or(usize::MAX, |at| at + 1)
    });
    (id, state, label, picture.label.clone().unwrap_or_default())
}

/// The sheet: a vertical stack, one row per picture, no gaps.
///
/// The canvas is as wide as the widest picture and as tall as all of them
/// together. That layout is a pure function of the input, so tracing the same
/// file twice produces the same canvas, the same rects and therefore the same
/// bytes.
/// A picture's rect on the sheet: x, y, width, height.
type CellRect = (u32, u32, u32, u32);

fn layout(pictures: &[Traced]) -> (u32, u32, Vec<CellRect>) {
    let width = pictures
        .iter()
        .map(|picture| picture.image.width)
        .max()
        .unwrap_or(1);
    let mut rects = Vec::with_capacity(pictures.len());
    let mut y = 0;
    for picture in pictures {
        rects.push((0, y, picture.image.width, picture.image.height));
        y += picture.image.height;
    }
    (width.max(1), y.max(1), rects)
}

/// The whole document: manifest plus one path group per picture.
fn build(skin: &LegacySkin, pictures: &[Traced]) -> Result<String, String> {
    let (width, height, rects) = layout(pictures);
    let manifest = manifest(skin, pictures, &rects, (width, height));
    let cells: Vec<Cell<'_>> = pictures
        .iter()
        .zip(&rects)
        .map(|(picture, rect)| Cell {
            rect: *rect,
            image: &picture.image,
        })
        .collect();
    Ok(write::document(
        (width, height),
        &manifest,
        &write::paths(&cells),
    ))
}

/// The `<avro:skin>` manifest for a traced skin.
///
/// Every rectangle comes from the legacy geometry; nothing is invented. In
/// particular `hit` equals `draw`: the legacy format has no hit rectangles, and
/// the original's 36 px emblem gutter is a property of the hand-tuned default
/// skin, not of a trace (§3.4).
fn manifest(
    skin: &LegacySkin,
    pictures: &[Traced],
    rects: &[(u32, u32, u32, u32)],
    canvas: (u32, u32),
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, r#"<avro:skin format="svg" version="1">"#);
    if let Some(name) = &skin.name {
        let _ = writeln!(out, "  <avro:name>{}</avro:name>", escape(name));
    }
    if let Some(designer) = &skin.designer {
        let _ = writeln!(out, "  <avro:designer>{}</avro:designer>", escape(designer));
    }
    if let Some(comment) = &skin.comment {
        let _ = writeln!(out, "  <avro:comment>{}</avro:comment>", escape(comment));
    }
    let _ = writeln!(
        out,
        "  <avro:bar width=\"{}\" height=\"{}\">",
        skin.bar.0, skin.bar.1,
    );
    if let Some((index, _)) = pictures
        .iter()
        .enumerate()
        .find(|(_, picture)| picture.id == "background")
    {
        let (x, y, w, h) = rects[index];
        let _ = writeln!(out, "    <avro:background rect=\"{x},{y},{w},{h}\"/>",);
    }
    let _ = writeln!(out, "  </avro:bar>");

    for button in &skin.buttons {
        if button.id == "keyboard-mode" {
            write_mode(&mut out, button, pictures, rects);
        } else {
            write_button(&mut out, button, pictures, rects);
        }
    }
    if let Some((index, _)) = pictures
        .iter()
        .enumerate()
        .find(|(_, picture)| picture.id == "preview")
    {
        let (x, y, w, h) = rects[index];
        let _ = writeln!(out, "  <avro:preview rect=\"{x},{y},{w},{h}\"/>");
    }
    let _ = writeln!(out, "</avro:skin>");
    let _ = canvas;
    out
}

/// One of the eight plain buttons.
fn write_button(
    out: &mut String,
    button: &ButtonDecl,
    pictures: &[Traced],
    rects: &[(u32, u32, u32, u32)],
) {
    let mut attrs = String::new();
    for state in [State::Normal, State::Over, State::Down] {
        if let Some((index, _)) = pictures.iter().enumerate().find(|(_, picture)| {
            picture.id == button.id && picture.state == state && picture.label.is_none()
        }) {
            let (x, y, w, h) = rects[index];
            let _ = write!(attrs, " {}=\"{x},{y},{w},{h}\"", state.as_str());
        }
    }
    let (x, y, w, h) = (button.draw.x, button.draw.y, button.draw.w, button.draw.h);
    let _ = writeln!(
        out,
        "  <avro:button id=\"{}\" x=\"{x}\" y=\"{y}\" w=\"{w}\" h=\"{h}\"{attrs}/>",
        button.id,
    );
}

/// The mode button: six whole-tile states, never a plate/glyph split.
///
/// A legacy mode tile is an opaque composite of plate and word; splitting it
/// would be a guess and would not diff to zero (§3.5, §8.4).
fn write_mode(
    out: &mut String,
    button: &ButtonDecl,
    pictures: &[Traced],
    rects: &[(u32, u32, u32, u32)],
) {
    let (x, y, w, h) = (button.draw.x, button.draw.y, button.draw.w, button.draw.h);
    let _ = writeln!(
        out,
        "  <avro:mode id=\"{}\" x=\"{x}\" y=\"{y}\" w=\"{w}\" h=\"{h}\">",
        button.id,
    );
    for label in ["English", "বাংলা"] {
        for state in [State::Normal, State::Over, State::Down] {
            if let Some((index, _)) = pictures.iter().enumerate().find(|(_, picture)| {
                picture.id == button.id
                    && picture.state == state
                    && picture.label.as_deref() == Some(label)
            }) {
                let (rx, ry, rw, rh) = rects[index];
                let _ = writeln!(
                    out,
                    "    <avro:state state=\"{}\" label=\"{}\" rect=\"{rx},{ry},{rw},{rh}\"/>",
                    state.as_str(),
                    escape(label),
                );
            }
        }
    }
    let _ = writeln!(out, "  </avro:mode>");
}

/// The five characters XML needs escaped in text and attribute content.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(id: &str, width: u32, height: u32) -> Traced {
        Traced {
            id: String::from(id),
            state: State::Normal,
            label: None,
            image: RgbaImage {
                width,
                height,
                pixels: [255, 0, 0, 255].repeat((width * height) as usize),
            },
        }
    }

    #[test]
    fn the_sheet_is_a_vertical_stack_with_no_gaps() {
        let pictures = vec![picture("background", 5, 2), picture("tools", 3, 4)];
        let (width, height, rects) = layout(&pictures);
        assert_eq!((width, height), (5, 6), "widest picture, summed heights");
        assert_eq!(rects, vec![(0, 0, 5, 2), (0, 2, 3, 4)]);
    }

    #[test]
    fn escaping_keeps_the_text_round_trippable() {
        assert_eq!(
            escape("A & B <c> \"d\" 'e'"),
            "A &amp; B &lt;c&gt; &quot;d&quot; &apos;e&apos;"
        );
    }

    #[test]
    fn the_sheet_order_does_not_depend_on_the_readers_hash_order() {
        // The bug this pins: the legacy reader keeps its pictures in a hash map,
        // so two mode tiles for the same state arrive in an arbitrary order. A
        // trace that followed that order would produce different bytes on
        // different runs, and `fc /b` would fail.
        let tile = |id: &str, state, label: Option<&str>| Traced {
            id: String::from(id),
            state,
            label: label.map(String::from),
            image: picture("x", 4, 4).image,
        };
        let mut shuffled = [
            picture("tools", 4, 4),
            tile("keyboard-mode", State::Over, Some("বাংলা")),
            tile("keyboard-mode", State::Normal, Some("English")),
            tile("keyboard-mode", State::Normal, Some("বাংলা")),
            picture("background", 4, 4),
            picture("avro-icon", 4, 4),
        ];
        shuffled.sort_by_key(rank);
        let first: Vec<_> = shuffled
            .iter()
            .map(|p| (p.id.clone(), p.state.as_str(), p.label.clone()))
            .collect();
        shuffled.reverse();
        shuffled.sort_by_key(rank);
        let second: Vec<_> = shuffled
            .iter()
            .map(|p| (p.id.clone(), p.state.as_str(), p.label.clone()))
            .collect();
        assert_eq!(first, second, "the same pictures sort to the same sheet");
        assert_eq!(first[0].0, "background", "the backdrop is first");
        assert_eq!(first[1].0, "avro-icon");
        assert_eq!(
            first.last().map(|entry| entry.0.as_str()),
            Some("tools"),
            "the controls keep the format's order",
        );
    }
}
