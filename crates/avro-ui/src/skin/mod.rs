//! Skin identity, discovery and the fallback chain (`docs/SKIN_FORMAT.md`).
//!
//! A `.avroskin` file is one of two things: a **vector** skin (an SVG document
//! carrying an `urn:avro:skin` manifest in its `<metadata>`) or a **legacy v5**
//! skin (the Delphi document with base64 BMP images, which announces itself with
//! `AvroKeyboardVersion` = `5` — its root element may be `<Layout>` or the older
//! `<Skin>`, and the version node is what decides, see [`sniff`]). The format is
//! decided by the file's content, never by its name, and one file is always one
//! skin.
//!
//! This module is the part that decides *which file an id means* and *what to do
//! when it cannot be read*. The parsers live beside it: `render.rs` for the
//! vector format and `legacy.rs` for the Delphi one, both behind the same
//! `skin` feature. Nothing here needs Slint or a display, so `cargo test -p
//! avro-ui --features skin` covers it on a machine with no window server.
//!
//! **Why a feature.** `avro-tsf` links this crate into a text-service DLL, and
//! the vector path drags in `resvg`/`usvg`/`roxmltree`. With `skin` off none of
//! them is in the normal dependency graph — `cargo tree -p avro-tsf -i resvg -e
//! normal` prints nothing — which is the invariant R-D46 set for Slint and
//! R-D47 extends to the rasteriser. (The *unfiltered* `cargo tree` command does
//! print a chain through `slint-build`; that is a build dependency and never
//! reaches the artefact.)
//!
//! **What is not here.** Deciding whether a skin *renders* is the readers' work:
//! [`VectorSkin`] parses and rasterises the SVG format, and the legacy reader
//! follows. [`resolve`] takes that decision as a closure, so the fallback chain
//! is testable without either reader — and the controller drops the real loader
//! into it unchanged.

use std::fmt;
use std::path::PathBuf;

mod bmp;
mod cache;
mod choice;
mod legacy;
mod manifest;
mod render;
mod scan;
mod sniff;
mod types;

pub mod notice;

pub use cache::{CacheKey, RenderCache};
pub use choice::{Choice, SkinPreference, resolve};
pub use legacy::LegacySkin;
pub use notice::Notice;
pub use render::{AssetRef, RgbaImage, VectorSkin, fingerprint};
pub use scan::{
    discover, ensure_user_skin_dir, install_skin_dir, scan, scan_report, search_paths,
    user_skin_dir,
};
pub use sniff::sniff;
pub use types::{Align, AssetDecl, AssetKind, ButtonDecl, LabelStyle, Limits, Rect, State, VAlign};

/// A skin of either format, already parsed.
///
/// The bar, `skin check` and `skin diff` all want "a skin", not "a vector skin or
/// a legacy one": the two carry the same geometry types and the same picture
/// keys, so one enum is all the branching the callers need. It is what makes a
/// traced file and the legacy file it came from comparable picture by picture.
#[derive(Debug)]
pub enum Assets {
    /// An SVG skin with an `urn:avro:skin` manifest.
    ///
    /// Boxed because a parsed SVG tree is an order of magnitude larger than the
    /// legacy reader's maps, and an unboxed variant would make every `Assets`
    /// value pay for the bigger case.
    Vector(Box<VectorSkin>),
    /// A Delphi v5 `<Layout>` document.
    Legacy(LegacySkin),
}

/// Loads a skin of whichever format the bytes are.
///
/// # Errors
///
/// [`SkinError::NotASkin`] and the rest of [`sniff`]'s, then the chosen
/// reader's.
pub fn load_any(bytes: &[u8], limits: &Limits) -> Result<Assets, SkinError> {
    match sniff(bytes)? {
        SkinFormat::Vector => {
            VectorSkin::load(bytes, limits).map(|skin| Assets::Vector(Box::new(skin)))
        }
        SkinFormat::LegacyV5 => LegacySkin::load(bytes, limits).map(Assets::Legacy),
    }
}

impl Assets {
    /// The bar's logical size.
    #[must_use]
    pub fn bar_size(&self) -> (u32, u32) {
        match self {
            Self::Vector(skin) => skin.bar_size(),
            Self::Legacy(skin) => skin.bar,
        }
    }

    /// Every control the skin declares, present ones only.
    #[must_use]
    pub fn buttons(&self) -> &[ButtonDecl] {
        match self {
            Self::Vector(skin) => skin.buttons(),
            Self::Legacy(skin) => &skin.buttons,
        }
    }

    /// Which format this is.
    #[must_use]
    pub fn format(&self) -> SkinFormat {
        match self {
            Self::Vector(_) => SkinFormat::Vector,
            Self::Legacy(_) => SkinFormat::LegacyV5,
        }
    }

    /// The picture for a reference, at 1×.
    ///
    /// The bar's controller wants "the pixels for this control in this state",
    /// not "a vector skin or a legacy one"; this is that question, once, so no
    /// caller has to match on the enum. A vector skin rasterises (its pictures
    /// are artwork); a legacy one hands back the decoded bitmap.
    ///
    /// # Errors
    ///
    /// [`SkinError::MissingAsset`] when the skin declares nothing for the
    /// reference, and whatever the rasteriser reports.
    pub fn image(&self, asset: &AssetRef<'_>) -> Result<RgbaImage, SkinError> {
        self.image_at(asset, 1)
    }

    /// The picture for a reference at an integer scale.
    ///
    /// A legacy skin's art is 1× only, so a higher scale is a **nearest-neighbour
    /// enlargement**: hard edges, never a blur (`docs/SKIN_FORMAT.md` §6.5). A
    /// vector skin rasterises at the scale instead, which is the whole point of
    /// the format.
    ///
    /// # Errors
    ///
    /// [`SkinError::MissingAsset`], [`SkinError::BadScale`], and the rasteriser's
    /// own refusals.
    pub fn image_at(&self, asset: &AssetRef<'_>, scale: u32) -> Result<RgbaImage, SkinError> {
        match self {
            Self::Vector(skin) => skin.render(asset, scale),
            Self::Legacy(skin) => {
                let image = skin.image(asset).ok_or_else(|| {
                    SkinError::MissingAsset(format!(
                        "{} ({}, {})",
                        asset.id,
                        asset.state.as_str(),
                        asset.label.unwrap_or("-"),
                    ))
                })?;
                Ok(enlarge(image, scale)?)
            }
        }
    }

    /// The picker's preview picture, when the skin ships one.
    ///
    /// A legacy file's `<Preview>` is decoded by its reader; a vector skin
    /// declares an `<avro:preview>` rectangle, which is an asset like any other.
    #[must_use]
    pub fn preview(&self) -> Option<RgbaImage> {
        match self {
            Self::Vector(skin) => skin.preview().and_then(|_| {
                skin.render(&AssetRef::new("preview", State::Normal, None), 1)
                    .ok()
            }),
            Self::Legacy(skin) => skin.preview.clone(),
        }
    }

    /// Whether the skin has a **whole-state tile** for a reference.
    ///
    /// The mode button needs to know the difference between "a picture of the
    /// whole button, text included" and "a plate that still needs its word":
    /// both rasterise to an image, but only the first may suppress the live text
    /// (`docs/SKIN_FORMAT.md` §3.5). A legacy skin's every picture is a whole
    /// tile; a vector skin's `<avro:plate>` is not.
    #[must_use]
    pub fn is_whole_tile(&self, asset: &AssetRef<'_>) -> bool {
        match self {
            Self::Vector(skin) => skin
                .asset(asset)
                .is_some_and(|decl| matches!(decl.kind, AssetKind::Tile { .. })),
            Self::Legacy(skin) => skin.image(asset).is_some(),
        }
    }
}

/// A nearest-neighbour enlargement, for a format whose art is 1× only.
fn enlarge(image: &RgbaImage, scale: u32) -> Result<RgbaImage, SkinError> {
    if scale == 0 {
        return Err(SkinError::BadScale(scale));
    }
    if scale == 1 {
        return Ok(image.clone());
    }
    let width = image.width.saturating_mul(scale);
    let height = image.height.saturating_mul(scale);
    let mut pixels = vec![0_u8; (width as usize) * (height as usize) * 4];
    for y in 0..height {
        for x in 0..width {
            let source = image.pixel(x / scale, y / scale).unwrap_or([0, 0, 0, 255]);
            let at = ((y * width + x) * 4) as usize;
            pixels[at..at + 4].copy_from_slice(&source);
        }
    }
    Ok(RgbaImage {
        width,
        height,
        pixels,
    })
}

/// The namespace the vector manifest lives in (`docs/SKIN_FORMAT.md` §3.1).
///
/// The prefix is not significant — `avro:` is a convenience — so every reader
/// matches on this namespace and not on a spelling.
pub const AVRO_NAMESPACE: &str = "urn:avro:skin";

/// The extension every skin uses, whichever format it is.
pub const SKIN_EXTENSION: &str = "avroskin";

/// The largest skin file this build will read, in bytes.
///
/// A skin is artwork plus a manifest; the traced WMP 11 default is a few hundred
/// kilobytes, so four mebibytes is generous. The limit exists so a mistyped path
/// or a hostile file cannot make the bar read a gigabyte before deciding it is
/// not a skin.
pub const MAX_SKIN_BYTES: usize = 4 * 1024 * 1024;

/// The nine button ids, in the bar's own order.
///
/// They are semantic, not decorative: the bar's behaviour is bound to each one,
/// so a skin may move a button but not rename it or drop it
/// (`docs/SKIN_FORMAT.md` §3.3). [`sniff`] does not use this list — a manifest
/// that is merely missing a button still identifies as a vector skin — but every
/// reader of a manifest and the picker do.
pub const BUTTON_IDS: [&str; 9] = [
    "avro-icon",
    "keyboard-mode",
    "keyboard-layout",
    "layout-viewer",
    "avro-mouse",
    "tools",
    "web",
    "help",
    "exit",
];

/// Which of the two `.avroskin` formats a file is.
///
/// The variants are ordered so that a sort puts vector first, which is also the
/// order the picker prefers and the order [`SkinPreference::Auto`] tries them
/// in. `LegacyV5` has no v4 sibling on purpose: a v4 document is recognised by
/// [`sniff`] from its `AvroKeyboardVersion` and refused there, never handed to a
/// reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkinFormat {
    /// An SVG document with an `urn:avro:skin` manifest in its `<metadata>`.
    Vector,
    /// The Delphi v5 document: base64 BMP images in XML nodes.
    ///
    /// The root may be `<Layout>` (eight of the twelve shipped files) or the
    /// older `<Skin>` (the four `Avro Flat` skins); the version node decides.
    LegacyV5,
}

impl SkinFormat {
    /// The word the picker shows as the format badge.
    ///
    /// "classic" rather than "v5" because that is what the file's users call it:
    /// the shipped legacy default is `Default (Classic).avroskin`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vector => "vector",
            Self::LegacyV5 => "classic",
        }
    }
}

impl fmt::Display for SkinFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The id of a skin: its file stem, verbatim.
///
/// It is a newtype rather than a bare `String` because two strings that look
/// alike mean different things here: the *id* names a file (it is what a
/// settings file stores and what [`resolve`] matches), while the *display name*
/// may come from inside the file and is not unique — the shipped `Avro Vista`
/// 1.0 and 2.0 both call themselves `Avro Vista` (`docs/SKIN_FORMAT.md` §7.1).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SkinId(String);

impl SkinId {
    /// An id from any string.
    ///
    /// No normalisation happens: the id is the file stem as the filesystem
    /// reports it, and a picker that folded case would merge two skins on a
    /// case-sensitive volume.
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The id as it is written on disk.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SkinId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for SkinId {
    fn from(id: &str) -> Self {
        Self::new(id)
    }
}

/// One `.avroskin` file found on disk.
///
/// `format` is already decided by [`sniff`] when the entry is built, so a
/// picker can show the badge and a loader can pick the reader without touching
/// the file again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinEntry {
    /// The file stem, which is the skin's identity.
    pub id: SkinId,
    /// Where the file was found.
    pub path: PathBuf,
    /// Which format the file's content is.
    pub format: SkinFormat,
    /// The display name from inside the file, when it has a non-empty one.
    ///
    /// `None` means "use the id": the legacy files carry `<SkinName>` and the
    /// vector ones `<avro:name>`, and either may be absent or empty. It is
    /// deliberately not defaulted here — the caller that draws the row knows
    /// whether it wants the id's spelling or the file's.
    pub name: Option<String>,
}

impl SkinEntry {
    /// The name a picker shows: the file's own, or the id when it has none.
    #[must_use]
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or_else(|| self.id.as_str())
    }
}

/// A `.avroskin` file that is not a skin this build can use.
///
/// The path is kept because the message a user needs is "which file", and the
/// error is kept whole because it is the same [`SkinError`] a loader would have
/// returned — a file that cannot even be sniffed should say so in the same words
/// as one that parses but validates badly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinProblem {
    /// The file that failed.
    pub path: PathBuf,
    /// Why it is not a skin.
    pub error: SkinError,
}

/// What a scan of one directory (or of all of them) found.
///
/// Separate from a bare `Vec<SkinEntry>` because "this directory holds three
/// skins" and "these two files are broken" are both facts a picker has to show,
/// and only one of them is an error. [`scan`] drops the problems so that a
/// caller who only wants the skins does not have to write `let _ = report`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanReport {
    /// The usable skins, in a deterministic order.
    pub entries: Vec<SkinEntry>,
    /// The `.avroskin` files that could not be read, with the reason.
    pub problems: Vec<SkinProblem>,
}

impl ScanReport {
    /// Whether anything was found at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.problems.is_empty()
    }
}

/// Why a file is not a skin, or why a skin could not be loaded.
///
/// One variant per rejection in `docs/SKIN_FORMAT.md` §3.6 and §6.5, because the
/// message is the product: a user who drops a file into the skin directory has
/// only the bar's one-line notice to act on, and "invalid skin" would be a
/// useless sentence. Variants carry the value that was found, not a pipe
/// character, wherever the value changes what the user does next.
///
/// Not every variant is constructed by every phase: [`sniff`] raises the
/// identification ones, `render.rs` the manifest and security ones, `legacy.rs`
/// the image ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkinError {
    /// There is no root element to look at: not a document at all (a README, a
    /// PNG, a ZIP, an empty file, an unterminated comment).
    ///
    /// An SVG is *not* in this category: it is XML and it has a root, so it is
    /// either a skin or a `MissingManifest` ([`SkinError::MissingManifest`]).
    NotASkin,
    /// The file *is* a skin, of a version this build does not read.
    ///
    /// Carries the version. A legacy v4 document answers `4` whatever its root
    /// element, a document with no version node answers `none`, and a vector
    /// manifest that declares `version="2"` answers `2`. They are the same
    /// message because the user's next step is the same — find a version this
    /// build understands — and never "convert it", which this code does not do
    /// (the original's converter is a non-goal).
    UnsupportedVersion(String),
    /// A `<!DOCTYPE …>` before the root element.
    ///
    /// A skin carries no entities and no external subset, and accepting a DTD
    /// means accepting an entity-expansion parser surface for no gain
    /// (`docs/SKIN_FORMAT.md` §2).
    DtdNotAllowed,
    /// The file is larger than [`MAX_SKIN_BYTES`].
    TooLarge {
        /// The size that was found.
        bytes: usize,
        /// The limit that was exceeded.
        limit: usize,
    },
    /// The file could not be read: permissions, a vanished directory, a broken
    /// volume.
    ///
    /// The OS error is flattened to a string because [`SkinError`] is `Clone` and
    /// `Eq`, which `std::io::Error` is not; the message it already carries is
    /// the useful part.
    Io(String),
    /// The document is not well-formed XML (or not UTF-8, which XML requires).
    Malformed(String),
    /// An SVG whose root is not a skin: no `urn:avro:skin` manifest is reachable
    /// from `<metadata>`. This is the "layout-only SVG" refusal.
    MissingManifest,
    /// More than one `urn:avro:skin` manifest, so the file does not name one
    /// skin.
    DuplicateManifest,
    /// The sheet canvas cannot be used: a resolution-dependent unit, a
    /// `viewBox` that scales the artwork, a size over the limit, or no integer
    /// size at all.
    BadCanvas(String),
    /// The manifest declares more assets than the limit allows.
    TooManyAssets {
        /// How many were declared.
        declared: usize,
        /// The limit that was exceeded.
        limit: usize,
    },
    /// An `avro:*` element the format does not define.
    ///
    /// An error rather than a warning on purpose: a typo must not silently drop
    /// a button.
    UnknownElement(String),
    /// An attribute on an `avro:*` element that the format does not define.
    UnknownAttribute(String),
    /// A required attribute is absent.
    MissingAttribute {
        /// The element, by its local name.
        element: &'static str,
        /// The attribute's name.
        attribute: &'static str,
    },
    /// One of the nine ids is not declared.
    MissingButton(String),
    /// One of the nine ids is declared more than once, so the bar cannot know
    /// which rectangle to use.
    DuplicateButton(String),
    /// An id outside the fixed nine: the bar has no behaviour to bind it to.
    UnknownButton(String),
    /// An id declared with the wrong element: `keyboard-mode` is an
    /// `<avro:mode>`, the other eight are `<avro:button>`.
    WrongKind {
        /// The id, as the manifest spells it.
        id: String,
        /// The element it must be declared with.
        expected: &'static str,
    },
    /// A rectangle is unusable: not four integers, zero-sized, sized unlike its
    /// control, or outside the canvas.
    BadRect {
        /// Which rectangle, in the words of the manifest (`avro-icon normal`).
        what: String,
        /// What is wrong with it.
        why: String,
    },
    /// A `state` value other than `normal`, `over` or `down`.
    BadState(String),
    /// Two tiles claim the same `(state, label)`, so the winner would depend on
    /// document order.
    DuplicateState {
        /// The state that is repeated.
        state: String,
        /// The label it is repeated for.
        label: String,
    },
    /// A button has no `normal` art, so there is nothing to draw at rest.
    MissingNormal(String),
    /// A legacy node the reader requires is absent.
    MissingNode(String),
    /// A manifest element the format allows only once appears twice.
    ///
    /// Two bars or two previews leave the reader choosing by document order,
    /// which is the one thing a manifest must never decide.
    DuplicateElement(String),
    /// An attribute's value is unusable: not a whole number, not one of the
    /// allowed words, a colour that is not `#rrggbb`, a weight outside 100–900.
    InvalidAttribute {
        /// The element, by its local name, with the `avro:` prefix when it has
        /// one (`avro:bar`, `svg`).
        element: String,
        /// The attribute's name.
        attribute: String,
        /// What is wrong with the value.
        why: String,
    },
    /// A reference names a picture the skin does not declare.
    ///
    /// The bar only asks for the nine controls and the two sheet pictures, so
    /// this is a skin that validated but is missing the state the bar wants —
    /// which the format's fallbacks (`over`/`down` to `normal`) already reduce to
    /// almost nothing.
    MissingAsset(String),
    /// A render was asked for at scale zero.
    ///
    /// The scale is an integer for a reason (§4, rule 1): a fractional scale
    /// would need a resample the contract forbids, and zero would produce an
    /// empty bitmap with no error of its own.
    BadScale(u32),
    /// A `<use>` reference that comes back to where it started.
    ///
    /// Refused rather than followed: a cycle is a hang in any renderer that
    /// expands references, and `usvg` would have to detect it too.
    CyclicReference(String),
    /// A document nested deeper than the limit.
    ///
    /// `usvg` recurses per container, so the depth is a stack-overflow budget,
    /// not a style rule; the element is named because "too deep" without a
    /// location is not a message an author can act on.
    NestingTooDeep {
        /// The element that crossed the line, by local name.
        element: String,
        /// How deep it was.
        depth: usize,
        /// The limit that was exceeded.
        limit: usize,
    },
    /// A version-1 skin carries no raster content.
    ///
    /// Not a style preference: with `raster-images` off, `usvg` skips the image
    /// and logs a line nobody reads, so accepting one would be the silent hole
    /// the whole security pass exists to close. It is refused for every
    /// reference, `data:` URIs included.
    RasterNotAllowed,
    /// A BMP bit depth this build does not read.
    UnsupportedBitDepth(u16),
    /// A BMP compression mode this build does not implement, named as Windows
    /// names it so the author can re-export.
    UnsupportedCompression(String),
    /// The decoded bytes are not a readable BMP: bad magic, a truncated header,
    /// a palette that is too short, a row stride that disagrees with the size.
    BadBitmap(String),
    /// An element a skin may not contain at all (`<script>`, `<foreignObject>`,
    /// `<text>`, `<tspan>`).
    ForbiddenElement(String),
    /// A reference that leaves the file (an external `href`, a `file:` URL).
    ExternalReference(String),
    /// A `<use>` chain deeper than the limit, which is how a cycle arrives.
    UseTooDeep {
        /// The depth that was reached.
        depth: usize,
        /// The limit that was exceeded.
        limit: usize,
    },
}

impl fmt::Display for SkinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotASkin => write!(
                f,
                "not an Avro skin: neither an SVG skin nor a legacy `<Layout>` document",
            ),
            Self::UnsupportedVersion(version) => write!(
                f,
                "skin version `{version}` is not supported (this build reads legacy version 5 and \
                 vector version 1)",
            ),
            Self::DtdNotAllowed => {
                write!(
                    f,
                    "a skin must not declare a DTD (remove the `<!DOCTYPE ...>` line)"
                )
            }
            Self::TooLarge { bytes, limit } => {
                write!(f, "the skin is {bytes} bytes; the limit is {limit}")
            }
            Self::Io(why) => write!(f, "cannot read the skin: {why}"),
            Self::Malformed(why) => write!(f, "the skin is not well-formed XML: {why}"),
            Self::MissingManifest => write!(
                f,
                "this SVG has no `{AVRO_NAMESPACE}` manifest in its `<metadata>`",
            ),
            Self::DuplicateManifest => write!(f, "the file declares more than one skin manifest"),
            Self::BadCanvas(why) => write!(f, "the sheet canvas is unusable: {why}"),
            Self::TooManyAssets { declared, limit } => {
                write!(
                    f,
                    "the skin declares {declared} assets; the limit is {limit}"
                )
            }
            Self::UnknownElement(element) => write!(f, "unknown skin element `<{element}>`"),
            Self::UnknownAttribute(attribute) => {
                write!(f, "unknown skin attribute `{attribute}`")
            }
            Self::MissingAttribute { element, attribute } => {
                write!(f, "`<{element}>` is missing the `{attribute}` attribute")
            }
            Self::MissingButton(id) => write!(f, "the skin does not declare the `{id}` button"),
            Self::DuplicateButton(id) => {
                write!(f, "the `{id}` button is declared more than once")
            }
            Self::UnknownButton(id) => write!(f, "`{id}` is not one of the nine button ids"),
            Self::WrongKind { id, expected } => {
                write!(f, "`{id}` must be declared as `<{expected}>`")
            }
            Self::BadRect { what, why } => write!(f, "the `{what}` rect is unusable: {why}"),
            Self::BadState(state) => {
                write!(f, "`{state}` is not a button state (normal, over, down)")
            }
            Self::DuplicateState { state, label } => {
                write!(f, "`{label}` has more than one `{state}` tile")
            }
            Self::MissingNormal(id) => write!(f, "the `{id}` button has no `normal` art"),
            Self::MissingNode(node) => write!(f, "the legacy skin has no `<{node}>`"),
            Self::DuplicateElement(element) => {
                write!(f, "`<{element}>` is declared more than once")
            }
            Self::InvalidAttribute {
                element,
                attribute,
                why,
            } => write!(f, "`<{element}>`'s `{attribute}` is unusable: {why}"),
            Self::MissingAsset(what) => {
                write!(f, "the skin declares no picture for `{what}`")
            }
            Self::BadScale(scale) => write!(
                f,
                "a scale of {scale} cannot be rasterised (the scale is at least 1)",
            ),
            Self::CyclicReference(id) => write!(
                f,
                "`<use href=\"#{id}\">` refers back to `#{id}`, which is a cycle",
            ),
            Self::NestingTooDeep {
                element,
                depth,
                limit,
            } => write!(
                f,
                "the artwork nests `{element}` at depth {depth}; the limit is {limit}",
            ),
            Self::RasterNotAllowed => write!(
                f,
                "a version 1 skin has no raster content: remove the `<image>` element \
                 (a `data:` URI counts as raster content)",
            ),
            Self::UnsupportedBitDepth(bits) => write!(
                f,
                "a {bits}-bit BMP is not supported (8, 16, 24 and 32 bpp are)",
            ),
            Self::UnsupportedCompression(mode) => write!(
                f,
                "BMP compression `{mode}` is not supported (BI_RGB and BI_BITFIELDS are)",
            ),
            Self::BadBitmap(why) => write!(f, "the image is not a readable BMP: {why}"),
            Self::ForbiddenElement(element) => {
                write!(f, "`<{element}>` is not allowed in a skin")
            }
            Self::ExternalReference(what) => {
                write!(
                    f,
                    "`{what}` points outside the file; a skin must be self-contained"
                )
            }
            Self::UseTooDeep { depth, limit } => {
                write!(f, "`<use>` nesting reaches {depth}; the limit is {limit}")
            }
        }
    }
}

impl std::error::Error for SkinError {}
