//! The small vocabulary the skin format is written in.
//!
//! [`Rect`], [`State`], [`AssetKind`] and the declarations around them are the
//! parse result both readers produce and every consumer — the bar, `skin check`,
//! `skin diff`, the cache — speaks. They are plain data with no rendering, no
//! Slint and no I/O, which is what lets the manifest parser be tested without a
//! display and the rasteriser be tested without a manifest.

/// A rectangle in sheet-canvas pixels, origin top-left.
///
/// Unsigned on purpose: a negative offset or size is a broken manifest, and
/// catching that at parse time keeps the renderer free of sign checks. The
/// arithmetic that would overflow (`x + w`) is done in `u64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rect {
    /// Left edge, in sheet-canvas pixels.
    pub x: u32,
    /// Top edge, in sheet-canvas pixels.
    pub y: u32,
    /// Width in pixels; at least 1 for any rect the format accepts.
    pub w: u32,
    /// Height in pixels; at least 1.
    pub h: u32,
}

impl Rect {
    /// A rectangle from its four numbers.
    #[must_use]
    pub const fn new(x: u32, y: u32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    /// Whether the whole rectangle fits inside a canvas of this size.
    #[must_use]
    pub fn is_inside(&self, width: u32, height: u32) -> bool {
        u64::from(self.x) + u64::from(self.w) <= u64::from(width)
            && u64::from(self.y) + u64::from(self.h) <= u64::from(height)
    }

    /// Whether the rectangle is exactly `w`×`h`.
    #[must_use]
    pub fn has_size(&self, w: u32, h: u32) -> bool {
        self.w == w && self.h == h
    }
}

/// Which picture of a control is drawn.
///
/// Ordered as the format documents the resolution order, and as the picker's
/// hover and press states are tried: rest, pointer-over, pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    /// Nothing is happening to the control.
    Normal,
    /// The pointer is over it.
    Over,
    /// The pointer is pressing it.
    Down,
}

impl State {
    /// The state a manifest attribute names, if it names one.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "normal" => Some(Self::Normal),
            "over" => Some(Self::Over),
            "down" => Some(Self::Down),
            _ => None,
        }
    }

    /// The spelling the format uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Over => "over",
            Self::Down => "down",
        }
    }
}

/// What one declared rectangle of the sheet is a picture of.
///
/// It is the whole taxonomy of the vector format (`docs/SKIN_FORMAT.md` §3.2):
/// a backdrop, a whole-state tile, a plate, a string's outline art, or the
/// picker's thumbnail. Anything a skin can declare is one of these.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetKind {
    /// The bar's backdrop, painted under everything else.
    Background,
    /// A complete picture of a control in one state.
    ///
    /// `label` is `Some` only for the keyboard-mode button, where the picture
    /// also depends on the runtime string; the other eight have `None`.
    Tile {
        /// Which state the tile is for.
        state: State,
        /// The label string it was drawn for, for the mode button.
        label: Option<String>,
    },
    /// A plate for one state, without any text (hand-authored mode art).
    Plate {
        /// Which state the plate is for.
        state: State,
    },
    /// Outline art for one label string, drawn over a plate.
    Glyphs {
        /// The exact string the art spells.
        text: String,
    },
    /// The rectangle the skin picker shows.
    Preview,
}

/// One picture a skin declares, and where it lives in the sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetDecl {
    /// The button id it belongs to (`avro-icon`, `keyboard-mode`, …), or
    /// `background` / `preview` for the two sheet-wide pictures.
    pub id: String,
    /// What the picture is.
    pub kind: AssetKind,
    /// Where it is in the sheet canvas.
    pub rect: Rect,
}

/// A control's geometry: where it is drawn and where it is clickable.
///
/// `hit` differs from `draw` for exactly one control in the shipped skin —
/// `avro-icon`, whose original clickable area is the 36 px menu gutter — and
/// that difference is skin data, never a constant in the bar
/// (`docs/SKIN_FORMAT.md` §3.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonDecl {
    /// The button id.
    pub id: String,
    /// Where the control's picture is drawn.
    pub draw: Rect,
    /// Where a click is claimed.
    pub hit: Rect,
}

/// Horizontal alignment of the mode button's live-text fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// Start of the label box.
    Start,
    /// Centre of the label box.
    Center,
    /// End of the label box.
    End,
}

/// Vertical alignment of the mode button's live-text fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VAlign {
    /// Top of the label box.
    Top,
    /// Middle of the label box.
    Middle,
    /// Bottom of the label box.
    Bottom,
}

/// The style of the mode button's live-text fallback (§3.5, rule 3).
///
/// The defaults are the values the bar measures today, not a design guess:
/// `Nirmala UI` 11.5 bold in `#f4f8ff`, centred in the label box. They are used
/// only when a skin has neither a state tile nor glyph art for the current
/// string, so a traced skin never reads them.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelStyle {
    /// Horizontal alignment.
    pub align: Align,
    /// Vertical alignment.
    pub valign: VAlign,
    /// Font family name.
    pub family: String,
    /// Font size in pixels.
    pub size: f32,
    /// Font weight, 100–900.
    pub weight: u16,
    /// Text colour, `#rrggbb`.
    pub color: String,
}

impl Default for LabelStyle {
    fn default() -> Self {
        Self {
            align: Align::Center,
            valign: VAlign::Middle,
            family: String::from("Nirmala UI"),
            size: 11.5,
            weight: 700,
            color: String::from("#f4f8ff"),
        }
    }
}

/// What a skin is allowed to cost before it is refused.
///
/// Injectable so a test can prove each limit is enforced without building a
/// four-mebibyte fixture. The defaults are the format's own numbers
/// (`docs/SKIN_FORMAT.md` §5), and they are deliberately generous: a skin is
/// artwork, and the point of the limit is to stop a mistyped path from reading a
/// gigabyte, not to ration an author.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The largest sheet canvas, in each dimension.
    pub max_canvas: u32,
    /// The largest skin file, in bytes.
    pub max_bytes: usize,
    /// The deepest `<use>` chain.
    pub max_use_depth: usize,
    /// The deepest element nesting in the artwork.
    ///
    /// `usvg` builds its tree by recursion, so a document nested a hundred
    /// thousand deep is a stack overflow rather than a slow render. Counting the
    /// nesting in the same pass that validates the artwork means the renderer
    /// never sees the document that would have overflowed.
    pub max_depth: usize,
    /// The most assets one skin may declare.
    pub max_assets: usize,
    /// The most device pixels one rasterised asset may cost.
    ///
    /// A per-asset budget, not a per-sheet one: `width × height × scale²` of the
    /// asset. The default is 4096×4096, which is one 4K frame; a 4096×4096 asset
    /// at scale 4 would be 16 384² = 268 megapixels, and this is what stops it
    /// becoming a 604 MiB allocation instead of an error.
    pub max_pixels: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_canvas: 4096,
            max_bytes: crate::skin::MAX_SKIN_BYTES,
            max_use_depth: 32,
            max_depth: 64,
            max_assets: 64,
            max_pixels: 4096 * 4096,
        }
    }
}
