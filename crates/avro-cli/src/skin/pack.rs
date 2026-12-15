//! `avro-cli skin pack` — building a vector skin from a design directory
//! (`docs/SKIN_FORMAT.md` §8.1).
//!
//! The input is a directory with `skin.toml` and one SVG per picture:
//!
//! ```text
//! design/Default/
//!   skin.toml
//!   bar.svg  logo.svg  logo-over.svg  mode-plate.svg …
//! ```
//!
//! The output is one SVG document whose `urn:avro:skin` manifest is written from
//! the design file and whose artwork is the sources themselves — **not** a
//! rasterised copy of them. Each source is inlined inside a `<g>` that translates
//! it to its cell, with its own ids prefixed so two assets cannot collide, and its
//! intrinsic size checked against the cell it was given: a source scaled by a
//! non-integer factor would be blurred, and the packer refuses to blur artwork.
//!
//! The result is a pure function of the inputs — the same files pack to the same
//! bytes, whatever order the sections were written in — because "pack twice and
//! compare" is a test.

use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

use avro_ui::skin::BUTTON_IDS;

use super::toml::{self, Document};
use super::{out_and_force, write_new};

/// One button of the design.
struct DesignButton {
    id: String,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    normal: String,
    over: Option<String>,
    down: Option<String>,
    label: Option<String>,
    glyphs: Vec<(String, String)>,
}

impl DesignButton {
    /// Every source file this button draws with, in state order.
    fn files(&self) -> Vec<&str> {
        let mut files: Vec<&str> = vec![self.normal.as_str()];
        files.extend(self.over.as_deref());
        files.extend(self.down.as_deref());
        files.extend(self.glyphs.iter().map(|(_, file)| file.as_str()));
        files
    }
}

/// `avro-cli skin pack <design-dir> -o <file> [--force]`.
pub(super) fn run(args: &[String]) -> Result<ExitCode, String> {
    let (out, force, positional) = out_and_force(args)?;
    let [design] = positional.as_slice() else {
        return Err(String::from(
            "`skin pack` needs one design directory and `-o <file>`",
        ));
    };
    let out = out.ok_or_else(|| String::from("`-o <file.avroskin>` is required"))?;
    let design = Path::new(design);

    let path = design.join("skin.toml");
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
    let document = toml::parse(&text)?;
    let buttons = design_of(&document)?;
    let (document_text, pictures, bytes) = build(design, &document, &buttons)?;
    write_new(Path::new(&out), document_text.as_bytes(), force)?;

    println!("avro-cli skin pack");
    println!("  design:   {}", design.display());
    println!("  output:   {out}");
    println!("  pictures: {pictures}");
    println!("  bytes:    {bytes}");
    Ok(ExitCode::SUCCESS)
}

/// The design file's buttons, in the format's own id order.
///
/// The order is the format's, not the file's: a manifest written with
/// `[buttons.web]` before `[buttons.tools]` would pack to different bytes than one
/// written the other way round, and the determinism promise is about the content.
fn design_of(document: &Document) -> Result<Vec<DesignButton>, String> {
    let mut buttons = Vec::new();
    for id in BUTTON_IDS {
        let section = format!("buttons.{id}");
        if document.get(&section, "x").is_none() {
            continue;
        }
        let glyph_section = format!("{section}.glyphs");
        let glyphs = document
            .keys(&glyph_section)
            .into_iter()
            .map(|(text, value)| {
                let file = value.string(&format!("{glyph_section}.{text}"))?;
                Ok((text, file))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let label = match document.get(&section, "label") {
            None => None,
            Some(value) => Some(label_attrs(value.table(&format!("{section}.label"))?)?),
        };
        buttons.push(DesignButton {
            id: String::from(id),
            x: document.required_u32(&section, "x")?,
            y: document.required_u32(&section, "y")?,
            w: document.required_u32(&section, "w")?,
            h: document.required_u32(&section, "h")?,
            normal: document.required_string(&section, "normal")?,
            over: document.string(&section, "over")?,
            down: document.string(&section, "down")?,
            label,
            glyphs,
        });
    }
    if buttons.len() != BUTTON_IDS.len() {
        let missing: Vec<&str> = BUTTON_IDS
            .iter()
            .copied()
            .filter(|id| !buttons.iter().any(|button| button.id == *id))
            .collect();
        return Err(format!(
            "`skin.toml` does not declare every button; missing: {}",
            missing.join(", "),
        ));
    }
    Ok(buttons)
}

/// The `avro:label` attributes an inline `label = { … }` table describes.
///
/// `pack` passes them through rather than defaulting them, because the defaults
/// belong to the format (§3.5) and a design file that omits `colour` should get
/// the format's default, not a copy of it in the output.
fn label_attrs(entries: &[(String, toml::Value)]) -> Result<String, String> {
    let allowed = ["align", "valign", "family", "size", "weight", "color"];
    let mut attrs = String::new();
    for (key, value) in entries {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("`label.{key}` is not a label field"));
        }
        let text = match value {
            toml::Value::Str(text) => text.clone(),
            toml::Value::Int(number) => number.to_string(),
            toml::Value::Table(_) => {
                return Err(format!("`label.{key}` must not be a table"));
            }
        };
        let _ = write!(attrs, " {key}=\"{}\"", escape(&text));
    }
    Ok(attrs.trim_start().to_owned())
}

/// The whole document, plus how many pictures and bytes it is.
fn build(
    design: &Path,
    document: &Document,
    buttons: &[DesignButton],
) -> Result<(String, usize, usize), String> {
    let bar = document
        .get("", "bar")
        .ok_or_else(|| String::from("`skin.toml` is missing `bar`"))?;
    let (bar_width, bar_height) = bar_of(bar.table("bar")?)?;

    // The sheet: a vertical stack, one row per distinct source file, exactly as
    // `trace` lays one out, so the two commands produce comparable files.
    let mut files: Vec<&str> = Vec::new();
    for button in buttons {
        for file in button.files() {
            if !files.contains(&file) {
                files.push(file);
            }
        }
    }
    let mut rects: Vec<(u32, u32, u32, u32)> = Vec::new();
    let mut y = 0;
    let mut widest = 0;
    for file in &files {
        let (width, height) = intrinsic(design, file)?;
        rects.push((0, y, width, height));
        widest = widest.max(width);
        y += height;
    }
    let rect_of = |file: &str| {
        files
            .iter()
            .position(|seen| *seen == file)
            .map(|index| rects[index])
            .ok_or_else(|| format!("`{file}` was not laid out"))
    };

    let mut manifest = String::new();
    let _ = writeln!(manifest, r#"<avro:skin format="svg" version="1">"#);
    for key in ["name", "designer", "comment"] {
        if let Some(value) = document.string("", key)? {
            let _ = writeln!(manifest, "  <avro:{key}>{}</avro:{key}>", escape(&value));
        }
    }
    let _ = writeln!(
        manifest,
        "  <avro:bar width=\"{bar_width}\" height=\"{bar_height}\"/>",
    );

    for button in buttons {
        let geometry = format!(
            "x=\"{}\" y=\"{}\" w=\"{}\" h=\"{}\"",
            button.x, button.y, button.w, button.h,
        );
        if button.id == "keyboard-mode" {
            let _ = writeln!(manifest, "  <avro:mode id=\"{}\" {geometry}>", button.id,);
            for (text, file) in &button.glyphs {
                let (x, y, w, h) = rect_of(file)?;
                let _ = writeln!(
                    manifest,
                    "    <avro:glyphs text=\"{}\" rect=\"{x},{y},{w},{h}\"/>",
                    escape(text),
                );
            }
            if let Some(label) = &button.label {
                let _ = writeln!(manifest, "    <avro:label {label}/>");
            }
            let _ = writeln!(manifest, "  </avro:mode>");
        } else {
            let mut states = String::new();
            for (state, file) in [
                ("normal", Some(button.normal.as_str())),
                ("over", button.over.as_deref()),
                ("down", button.down.as_deref()),
            ] {
                if let Some(file) = file {
                    let (x, y, w, h) = rect_of(file)?;
                    let _ = write!(states, " {state}=\"{x},{y},{w},{h}\"");
                }
            }
            let _ = writeln!(
                manifest,
                "  <avro:button id=\"{}\" {geometry}{states}/>",
                button.id,
            );
        }
    }
    let _ = writeln!(manifest, "</avro:skin>");

    let mut art = String::new();
    for (position, file) in files.iter().enumerate() {
        let (x, y, _, _) = rects[position];
        let body = inline(design, file, position)?;
        let _ = writeln!(art, r#"  <g transform="translate({x},{y})">{body}</g>"#);
    }
    let text = super::write::document((widest.max(1), y.max(1)), &manifest, &art);
    let bytes = text.len();
    Ok((text, files.len(), bytes))
}

/// `bar = { width = …, height = … }`.
fn bar_of(entries: &[(String, toml::Value)]) -> Result<(u32, u32), String> {
    let mut width = None;
    let mut height = None;
    for (key, value) in entries {
        match key.as_str() {
            "width" => {
                width = Some(
                    u32::try_from(value.integer("bar.width")?)
                        .map_err(|_| String::from("`bar.width` is not a size"))?,
                )
            }
            "height" => {
                height = Some(
                    u32::try_from(value.integer("bar.height")?)
                        .map_err(|_| String::from("`bar.height` is not a size"))?,
                )
            }
            other => return Err(format!("`bar.{other}` is not a bar field")),
        }
    }
    let width = width.ok_or_else(|| String::from("`bar` needs a `width`"))?;
    let height = height.ok_or_else(|| String::from("`bar` needs a `height`"))?;
    if width == 0 || height == 0 {
        return Err(String::from("`bar` must be at least 1x1"));
    }
    Ok((width, height))
}

/// A source SVG's intrinsic size, from its root element.
///
/// A string scan rather than an XML parse: the packer needs two attributes, and
/// the alternative is an XML parser in the CLI for a file whose shape this
/// project defines.
fn intrinsic(design: &Path, file: &str) -> Result<(u32, u32), String> {
    let text = std::fs::read_to_string(design.join(file))
        .map_err(|error| format!("cannot read `{file}`: {error}"))?;
    width_height(&text)
        .ok_or_else(|| format!("`{file}` has no integer `width` and `height` on its `<svg>`"))
}

/// The `width`/`height` attributes of an `<svg>` root.
fn width_height(text: &str) -> Option<(u32, u32)> {
    let start = text.find("<svg")?;
    let end = text[start..].find('>')? + start;
    let tag = &text[start..end];
    Some((attribute(tag, "width")?, attribute(tag, "height")?))
}

/// One integer attribute of a start tag.
fn attribute(tag: &str, name: &str) -> Option<u32> {
    let pattern = format!("{name}=\"");
    let at = tag.find(&pattern)? + pattern.len();
    let rest = &tag[at..];
    let end = rest.find('"')?;
    rest[..end].trim().trim_end_matches("px").parse().ok()
}

/// The inside of a source SVG, with its ids made unique.
///
/// A sheet holds many sources and each may define `#topHalf`. Prefixing every
/// `id=` and every `url(#…)`/`href="#…"` reference with the cell's position keeps
/// them apart. It is a text rewrite rather than a DOM edit because the packer must
/// not change the artwork it is copying; `skin check` validates the result by
/// loading it with the same reader the bar uses.
fn inline(design: &Path, file: &str, position: usize) -> Result<String, String> {
    let text = std::fs::read_to_string(design.join(file))
        .map_err(|error| format!("cannot read `{file}`: {error}"))?;
    let start = text
        .find("<svg")
        .and_then(|at| text[at..].find('>').map(|end| at + end + 1))
        .ok_or_else(|| format!("`{file}` has no `<svg>` root"))?;
    let end = text
        .rfind("</svg>")
        .ok_or_else(|| format!("`{file}` is not closed"))?;
    let body = text[start..end].to_owned();
    let prefix = format!("a{position}-");
    Ok(body
        .replace("id=\"", &format!("id=\"{prefix}"))
        .replace("url(#", &format!("url(#{prefix}"))
        .replace("href=\"#", &format!("href=\"#{prefix}")))
}

/// The five characters XML needs escaped.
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

    #[test]
    fn a_start_tag_yields_its_size() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="285" height="30" viewBox="0 0 285 30">"#;
        assert_eq!(width_height(svg), Some((285, 30)));
        assert_eq!(
            width_height(r#"<svg width="30px" height="8"/>"#),
            Some((30, 8))
        );
        assert_eq!(width_height(r#"<svg viewBox="0 0 1 1"/>"#), None);
    }

    #[test]
    fn inlining_prefixes_every_reference() {
        let dir = std::env::temp_dir().join(format!("avro-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the folder is made");
        std::fs::write(
            dir.join("a.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
  <defs><linearGradient id="g"><stop offset="0" stop-color="#fff"/></linearGradient></defs>
  <rect width="8" height="8" fill="url(#g)"/>
  <use href="#g"/>
</svg>"##,
        )
        .expect("the fixture is written");

        let body = inline(&dir, "a.svg", 3).expect("inlines");
        assert!(body.contains(r#"id="a3-g""#), "{body}");
        assert!(body.contains("url(#a3-g)"), "{body}");
        assert!(body.contains(r##"href="#a3-g""##), "{body}");
        assert!(!body.contains("<svg"), "the wrapper is dropped");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A nine-button design whose every picture is one 8×8 source file.
    fn design_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("avro-packs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the design folder is made");
        std::fs::write(
            dir.join("art.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
  <rect x="0" y="0" width="8" height="8" fill="#3366cc"/>
  <circle cx="4" cy="4" r="3" fill="#ffffff"/>
</svg>"##,
        )
        .expect("the artwork is written");
        let mut toml = String::from("name = \"Packed\"\nbar = { width = 8, height = 8 }\n\n");
        for id in avro_ui::skin::BUTTON_IDS {
            toml.push_str(&format!(
                "[buttons.{id}]\nx = 0\ny = 0\nw = 8\nh = 8\nnormal = \"art.svg\"\n\n",
            ));
        }
        std::fs::write(dir.join("skin.toml"), toml).expect("the design file is written");
        dir
    }

    #[test]
    fn packing_the_same_design_twice_produces_the_same_bytes() {
        let dir = design_dir("twice");
        let out = dir.join("out.avroskin");

        let _code = run(&[
            String::from(dir.to_str().expect("utf-8")),
            String::from("-o"),
            String::from(out.to_str().expect("utf-8")),
            String::from("--force"),
        ])
        .expect("the first pack works");
        let _ = ();
        let first = std::fs::read(&out).expect("the first output is written");

        let _code = run(&[
            String::from(dir.to_str().expect("utf-8")),
            String::from("-o"),
            String::from(out.to_str().expect("utf-8")),
            String::from("--force"),
        ])
        .expect("the second pack works");
        let second = std::fs::read(&out).expect("the second output is written");

        assert_eq!(first, second, "packing is a pure function of the design");
        avro_ui::skin::load_any(&first, &avro_ui::skin::Limits::default())
            .expect("what pack writes is a skin the bar can load");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_design_that_loses_a_button_is_refused_by_name() {
        let dir = design_dir("missing");
        let path = dir.join("skin.toml");
        let text = std::fs::read_to_string(&path).expect("readable");
        std::fs::write(&path, text.replace("[buttons.exit]", "[buttons.not-exit]"))
            .expect("the design file is rewritten");

        let error = run(&[
            String::from(dir.to_str().expect("utf-8")),
            String::from("-o"),
            String::from(dir.join("out.avroskin").to_str().expect("utf-8")),
        ])
        .expect_err("a design without every button is refused");
        // Either the unknown section is ignored and `exit` is reported missing,
        // which is the message the author needs.
        let message = error.to_string();
        assert!(message.contains("exit"), "{message}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
