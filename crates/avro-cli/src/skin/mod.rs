//! `avro-cli skin` — the authoring and verification commands
//! (`docs/SKIN_FORMAT.md` §8).
//!
//! Four verbs, on the two `.avroskin` formats:
//!
//! * `pack` builds a vector skin from a design directory;
//! * `check` validates a skin and rasterises every picture in it;
//! * `diff` compares two skins picture by picture, by exact bytes;
//! * `trace` rewrites a legacy v5 skin as an equivalent vector one.
//!
//! Everything here goes through [`avro_ui::skin`], which is the same code the bar
//! uses, so a skin that passes `check` is a skin the bar can draw. The CLI adds
//! no format knowledge of its own beyond the writer in [`write`] and the design
//! reader in [`toml`].

mod check;
mod diff;
mod golden;
mod pack;
mod toml;
mod trace;
mod write;

use std::path::Path;
use std::process::ExitCode;

use avro_ui::skin::{Assets, Limits, Rect, RgbaImage, State, load_any};

/// The verbs `skin` accepts.
const VERBS: [&str; 5] = ["pack", "check", "diff", "trace", "golden"];

/// Dispatches `avro-cli skin <verb> …`.
pub(crate) fn command(args: &[String], usage: &str) -> Result<ExitCode, String> {
    let Some((verb, rest)) = args.split_first() else {
        return Err(format!("missing skin verb\n\n{usage}"));
    };
    match verb.as_str() {
        "pack" => pack::run(rest),
        "check" => check::run(rest),
        "diff" => diff::run(rest),
        "trace" => trace::run(rest),
        "golden" => golden::run(rest),
        other => Err(format!(
            "unknown skin verb `{other}` (expected one of {})\n\n{usage}",
            VERBS.join(", "),
        )),
    }
}

/// One picture of a skin: what it is, where it is drawn, and its pixels.
///
/// `check` and `diff` work on these rather than on either format directly, which
/// is what lets the two paths be compared at all: a traced file and the legacy
/// file it came from describe the same pictures in different words.
pub(crate) struct Picture {
    /// The button id, or `background` / `preview`.
    pub id: String,
    pub state: State,
    pub label: Option<String>,
    /// The control's draw rect, in the skin's logical pixels.
    pub rect: Rect,
    /// The picture at 1×.
    pub image: RgbaImage,
}

impl Picture {
    /// The name a table row uses: `id`, or `id (state)` for the mode button.
    fn describe(&self) -> String {
        match &self.label {
            Some(label) => format!("{} {} [{label}]", self.id, self.state.as_str()),
            None => format!("{} {}", self.id, self.state.as_str()),
        }
    }
}

/// Every picture a skin holds, in one canonical order.
///
/// The order is `background`, the nine controls in the format's own order, then
/// `preview`, each control's states `normal`/`over`/`down`, each mode label in
/// `English`/`বাংলা` order. It is *not* the skin's document order: the legacy
/// reader keeps its pictures in a hash map, so a report that followed that order
/// would shuffle between runs and `diff` would be impossible to read.
pub(crate) fn pictures_at(assets: &Assets, scale: u32) -> Result<Vec<Picture>, String> {
    let mut pictures = Vec::new();
    match assets {
        Assets::Vector(skin) => {
            for decl in skin.assets() {
                let image = skin
                    .render_asset(decl, scale)
                    .map_err(|error| format!("{}: {error}", decl.id))?;
                let (state, label) = match &decl.kind {
                    avro_ui::skin::AssetKind::Tile { state, label } => (*state, label.clone()),
                    avro_ui::skin::AssetKind::Plate { state } => (*state, None),
                    avro_ui::skin::AssetKind::Glyphs { text } => {
                        (State::Normal, Some(text.clone()))
                    }
                    avro_ui::skin::AssetKind::Background | avro_ui::skin::AssetKind::Preview => {
                        (State::Normal, None)
                    }
                };
                pictures.push(Picture {
                    id: decl.id.clone(),
                    state,
                    label,
                    rect: decl.rect,
                    image,
                });
            }
        }
        Assets::Legacy(skin) => {
            for (id, state, label, image) in skin.images() {
                let rect = match id.as_str() {
                    "background" => Rect::new(0, 0, image.width, image.height),
                    "preview" => Rect::new(0, 0, image.width, image.height),
                    _ => skin
                        .button(id)
                        .map(|button| button.draw)
                        .unwrap_or(Rect::new(0, 0, image.width, image.height)),
                };
                pictures.push(Picture {
                    id: id.clone(),
                    state,
                    label: label.map(String::from),
                    rect,
                    image: scaled(image, scale),
                });
            }
            // `<Preview>` is a field of the skin, not one of its images: the
            // reader decodes it separately because it is optional and is not a
            // control state. Without this the preview never reaches a picture
            // list, and `check`, `diff` and `trace` all silently lose the
            // thirty-second picture — a whole row of the sheet.
            if let Some(preview) = &skin.preview {
                pictures.push(Picture {
                    id: String::from("preview"),
                    state: State::Normal,
                    label: None,
                    rect: Rect::new(0, 0, preview.width, preview.height),
                    image: scaled(preview, scale),
                });
            }
        }
    }
    pictures.sort_by_key(rank);
    Ok(pictures)
}

/// A nearest-neighbour enlargement of a legacy picture.
///
/// Legacy art is 1× only, so at a higher scale it is a doubled picture and never
/// a bilinear blur (`docs/SKIN_FORMAT.md` §6.5). Doing it here rather than in the
/// reader keeps the reader's pictures exactly as the file holds them.
fn scaled(image: &RgbaImage, scale: u32) -> RgbaImage {
    if scale == 1 {
        return image.clone();
    }
    let width = image.width * scale;
    let height = image.height * scale;
    let mut pixels = vec![0_u8; (width as usize) * (height as usize) * 4];
    for y in 0..height {
        for x in 0..width {
            let source = image.pixel(x / scale, y / scale).unwrap_or([0, 0, 0, 255]);
            let at = ((y * width + x) * 4) as usize;
            pixels[at..at + 4].copy_from_slice(&source);
        }
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}

/// The canonical sort key: `(id rank, state, label)`.
fn rank(picture: &Picture) -> (usize, u8, String) {
    let id = match picture.id.as_str() {
        "background" => 0,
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
    (id, state, picture.label.clone().unwrap_or_default())
}

/// A skin loaded from disk, whichever format it is.
pub(crate) fn load(path: &Path, limits: &Limits) -> Result<Assets, String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
    load_any(&bytes, limits).map_err(|error| format!("{}: {error}", path.display()))
}

/// Reads a file the user named, refusing a path that is not a regular file.
pub(crate) fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            format!("`{}` does not exist", path.display())
        } else {
            format!("cannot read `{}`: {error}", path.display())
        }
    })
}

/// Writes a file, refusing to clobber a `.avroskin` of the other format.
///
/// The refusal is the format's rule, not a convenience: the two formats are not
/// translations of each other, and overwriting one with the other destroys art
/// the user cannot regenerate (`docs/SKIN_FORMAT.md` §7.3).
pub(crate) fn write_new(path: &Path, bytes: &[u8], force: bool) -> Result<bool, String> {
    if path.exists() {
        if !force {
            return Err(format!(
                "`{}` already exists; pass --force to replace it",
                path.display(),
            ));
        }
        if let Ok(existing) = std::fs::read(path)
            && let Ok(found) = avro_ui::skin::sniff(&existing)
            && let Ok(made) = avro_ui::skin::sniff(bytes)
            && found != made
        {
            return Err(format!(
                "`{}` is a {} skin and this is a {} one; refusing to overwrite one format \
                 with the other (`--force` does not override this)",
                path.display(),
                found,
                made,
            ));
        }
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create `{}`: {error}", parent.display()))?;
    }
    std::fs::write(path, bytes)
        .map_err(|error| format!("cannot write `{}`: {error}", path.display()))?;
    Ok(true)
}

/// Parses `-o <path>` / `--force` style arguments shared by `pack` and `trace`.
pub(crate) fn out_and_force(
    args: &[String],
) -> Result<(Option<String>, bool, Vec<String>), String> {
    let mut out = None;
    let mut force = false;
    let mut positional = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        index += 1;
        match arg {
            "-o" | "--out" => {
                let value = args
                    .get(index)
                    .ok_or_else(|| format!("`{arg}` needs a file"))?;
                index += 1;
                out = Some(value.clone());
            }
            "--force" => force = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown option `{other}`"));
            }
            other => positional.push(other.to_owned()),
        }
    }
    Ok((out, force, positional))
}
