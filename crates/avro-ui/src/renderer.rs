//! The candidate card, drawn into premultiplied RGBA pixels.
//!
//! `tiny-skia` paints the shapes and `cosmic-text` (HarfRust) shapes the
//! Bengali text, so this file is the only place the card's geometry lives. A
//! platform shell hands over a [`CandidateViewModel`], a theme and a scale, and
//! gets back a bitmap and the places a click can land: no shell re-implements a
//! row, a dot or a colour (`docs/DECISIONS.md` R-D38).
//!
//! Nothing here is measured against a fixed width. The card is as wide as the
//! widest word it is showing, shaped by the same shaper that paints it, so a
//! page of one-letter words is compact and a page of compound words expands.

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent};
use tiny_skia::{BlendMode, FillRule, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};

use crate::candidate_model::{CandidateViewModel, Palette, Rgba, ThemeMode, WidthSizingPolicy};

/// The card's corner radius, in logical pixels.
pub const CARD_RADIUS: f32 = 12.0;
/// The padding between the card's edge and the first row.
pub const CARD_PADDING: f32 = 6.0;
/// The narrowest card, so a page of one-letter words still looks balanced.
pub const MIN_LOGICAL_WIDTH: f32 = 136.0;
/// The shortest card. A page of one row is still a card, not a sliver.
pub const MIN_LOGICAL_HEIGHT: f32 = 44.0;
/// The widest card; a word wider than this is truncated with an ellipsis.
pub const MAX_LOGICAL_WIDTH: f32 = 420.0;
/// The padding a row keeps on its left, before the index column.
pub const ITEM_LEFT_PAD: f32 = 12.0;
/// The padding between a word and the card's right edge when there is no rail.
pub const ITEM_RIGHT_PAD: f32 = 6.0;
/// The fixed-width column the index number sits in.
pub const INDEX_COL_WIDTH: f32 = 12.0;
/// The gap between the index column and the word.
pub const INDEX_WORD_GAP: f32 = 5.0;
/// The rail's width on the right of the card, held for the page dots. It is
/// kept narrow, so a row reaches almost the card's edge and the dots sit in
/// their own small column.
pub const RIGHT_RAIL_WIDTH: f32 = 13.0;
/// The room a paged card keeps between the end of a row and its right edge:
/// the row's own padding plus the dot rail. The reference card keeps 18 px
/// there; this is 19, inside the 18-26 px range that leaves the dots clear of
/// the words.
pub const RIGHT_RAIL_MARGIN: f32 = ITEM_RIGHT_PAD + RIGHT_RAIL_WIDTH;
/// The padding above and below a row's line, so the row reads as a pill.
pub const ROW_VERTICAL_PAD: f32 = 6.0;
/// The gap between two rows.
pub const ROW_GAP: f32 = 2.0;
/// The active row's corner radius.
pub const ROW_RADIUS: f32 = 7.0;
/// The accent pill on the active row.
pub const ACCENT_PILL_WIDTH: f32 = 3.5;
/// The accent pill's height.
pub const ACCENT_PILL_HEIGHT: f32 = 15.0;
/// The accent pill's distance from the row's edge.
pub const ACCENT_PILL_INSET: f32 = 3.0;
/// A page dot's diameter.
pub const PAGE_DOT: f32 = 6.0;
/// The current page's dot, elongated into this height.
pub const PAGE_DOT_ACTIVE: f32 = 10.0;
/// The gap between two page dots.
pub const PAGE_DOT_GAP: f32 = 6.0;
/// The word's font size.
pub const FONT_SIZE: f32 = 17.0;
/// The index's font size.
pub const INDEX_FONT_SIZE: f32 = 12.0;
/// The line height as a multiple of the font size: Bengali stacks signs below
/// the baseline, so a row is roomier than a Latin one would need.
pub const LINE_HEIGHT_SCALE: f32 = 1.48;
/// The font weight a plain row's word is set in.
pub const FONT_WEIGHT: u16 = 400;
/// The font weight the active row's word is set in.
pub const FONT_WEIGHT_ACTIVE: u16 = 500;
/// The font weight a row's index number is set in.
pub const INDEX_FONT_WEIGHT: u16 = 500;

/// The fonts the card is set in, best first. Every name is a hint: the shaper
/// falls back to whatever the system does have and still shapes Bengali
/// correctly, which is what keeps the three platforms identical.
pub const BENGALI_FAMILIES: &[&str] = &[
    "Nirmala UI",
    "Vrinda",
    "Noto Sans Bengali",
    "Noto Sans Bengali UI",
    "Hind Siliguri",
    "Lohit Bengali",
    "Kohinoor Bangla",
    "Bangla Sangam MN",
    "Bangla MN",
    "Shonar Bangla",
];

/// Where a click on the card lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitTarget {
    /// A candidate row, by its position on the page being shown.
    Row(usize),
    /// A page dot, by the zero-based page it jumps to.
    PageDot(usize),
}

/// One place a click can land, in the bitmap's pixels.
///
/// The coordinates are client coordinates of the bitmap the shell blits, so a
/// shell compares them with a mouse message's position as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitRegion {
    /// What a click here does.
    pub target: HitTarget,
    /// The region's left edge.
    pub x: i32,
    /// The region's top edge.
    pub y: i32,
    /// The region's width.
    pub width: i32,
    /// The region's height.
    pub height: i32,
}

impl HitRegion {
    /// Whether a point in the bitmap falls inside this region.
    #[must_use]
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

/// One painted card.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenderedPopup {
    /// The bitmap's width in physical pixels.
    pub width_px: u32,
    /// The bitmap's height in physical pixels.
    pub height_px: u32,
    /// The card's size in logical pixels.
    pub logical_card_size: (f32, f32),
    /// The card's top-left corner inside the bitmap, in physical pixels. The
    /// card fills the bitmap, so this is zero; a shell still adds it, because
    /// the renderer owns the question of where the card sits.
    pub card_inset_px: (i32, i32),
    /// The bitmap, premultiplied RGBA row-major from the top left.
    pub pixels_rgba: Vec<u8>,
    /// Every place a click can land, scaled to the bitmap.
    pub hit_regions: Vec<HitRegion>,
}

impl RenderedPopup {
    /// The same pixels as premultiplied BGRA, which is what a Windows top-down
    /// 32-bit `DIB` section reads.
    #[must_use]
    pub fn to_premultiplied_bgra(&self) -> Vec<u8> {
        let mut bgra = self.pixels_rgba.clone();
        for pixel in bgra.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        bgra
    }

    /// The region under a point in the bitmap, if any.
    ///
    /// A page dot is asked first: its rail overlaps the right end of a row, and
    /// a click in the rail belongs to the pager.
    #[must_use]
    pub fn hit_test(&self, x: i32, y: i32) -> Option<HitTarget> {
        self.hit_regions
            .iter()
            .find(|region| matches!(region.target, HitTarget::PageDot(_)) && region.contains(x, y))
            .or_else(|| self.hit_regions.iter().find(|region| region.contains(x, y)))
            .map(|region| region.target)
    }

    /// One pixel of the bitmap as premultiplied RGBA, if the point is inside.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width_px || y >= self.height_px {
            return None;
        }
        let index = (y as usize * self.width_px as usize + x as usize) * 4;
        let slice = self.pixels_rgba.get(index..index + 4)?;
        Some([slice[0], slice[1], slice[2], slice[3]])
    }
}

/// How one card is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderOptions {
    /// The theme the card is drawn in.
    pub theme: ThemeMode,
    /// The monitor's scale, where `1.0` is 96 DPI.
    pub scale_factor: f32,
    /// How the width is decided when the list has more than one page.
    pub width_policy: WidthSizingPolicy,
}

impl RenderOptions {
    /// The design's own scale, in `theme`, fitting the visible page.
    #[must_use]
    pub fn new(theme: ThemeMode) -> Self {
        Self {
            theme,
            scale_factor: 1.0,
            width_policy: WidthSizingPolicy::FitVisiblePage,
        }
    }

    /// The same options on a monitor of another scale.
    #[must_use]
    pub fn with_scale(mut self, scale_factor: f32) -> Self {
        self.scale_factor = scale_factor;
        self
    }

    /// The same options deciding their width another way.
    #[must_use]
    pub fn with_policy(mut self, width_policy: WidthSizingPolicy) -> Self {
        self.width_policy = width_policy;
        self
    }
}

/// The card's geometry for one render, in logical pixels.
#[derive(Clone, Copy, Debug)]
struct CardLayout {
    card_width: f32,
    card_height: f32,
    row_height: f32,
    /// The height the visible rows take, which is what a card draws when the
    /// page rail asks for nothing more.
    rows_height: f32,
    /// The widest word the card can show before it truncates.
    word_width: f32,
}

/// A shape built by one visit of a path builder.
fn shape(build: impl FnOnce(&mut PathBuilder)) -> Option<Path> {
    let mut builder = PathBuilder::new();
    build(&mut builder);
    builder.finish()
}

/// A rounded rectangle: a plain one when the radius is nothing, so a straight
/// edge stays exact.
fn round_rect(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Option<Path> {
    let width = width.max(0.0);
    let height = height.max(0.0);
    let radius = radius.min(width / 2.0).min(height / 2.0).max(0.0);
    let (left, top) = (x.round(), y.round());
    let (right, bottom) = ((x + width).round(), (y + height).round());
    if right <= left || bottom <= top {
        return None;
    }
    if radius < 1.0 {
        return Rect::from_ltrb(left, top, right, bottom).map(PathBuilder::from_rect);
    }
    // The control point distance that makes a cubic arc a quarter circle.
    let k = radius * 0.552_284_8;
    shape(|builder| {
        builder.move_to(left + radius, top);
        builder.line_to(right - radius, top);
        builder.cubic_to(
            right - radius + k,
            top,
            right,
            top + radius - k,
            right,
            top + radius,
        );
        builder.line_to(right, bottom - radius);
        builder.cubic_to(
            right,
            bottom - radius + k,
            right - radius + k,
            bottom,
            right - radius,
            bottom,
        );
        builder.line_to(left + radius, bottom);
        builder.cubic_to(
            left + radius - k,
            bottom,
            left,
            bottom - radius + k,
            left,
            bottom - radius,
        );
        builder.line_to(left, top + radius);
        builder.cubic_to(
            left,
            top + radius - k,
            left + radius - k,
            top,
            left + radius,
            top,
        );
        builder.close();
    })
}

/// The height of the page rail's stack: every dot, with the current page's
/// drawn taller, and the gaps between them, in logical pixels.
fn page_dot_stack_height(pages: usize, current: usize) -> f32 {
    let dot_height = |page: usize| {
        if page == current {
            PAGE_DOT_ACTIVE
        } else {
            PAGE_DOT
        }
    };
    let dots: f32 = (0..pages).map(dot_height).sum();
    dots + PAGE_DOT_GAP * pages.saturating_sub(1) as f32
}

/// A scale a bitmap can be asked for: finite and within reason.
fn sanitized_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale.clamp(0.5, 4.0)
    } else {
        1.0
    }
}

/// The card's text, shaped once and kept for the next keystroke.
///
/// Reading the system's fonts takes long enough to be felt on a keystroke, so
/// the font system and the glyph cache are built once and reused rather than
/// per frame.
pub struct CandidateRenderer {
    font_system: FontSystem,
    glyph_cache: SwashCache,
    family: &'static str,
}

impl Default for CandidateRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl CandidateRenderer {
    /// A renderer with the system's fonts read and its glyph cache ready.
    #[must_use]
    pub fn new() -> Self {
        let font_system = FontSystem::new();
        let family = pick_family(&font_system);
        Self {
            font_system,
            glyph_cache: SwashCache::new(),
            family,
        }
    }

    /// The face the card is set in: the first preferred family this system
    /// actually has, so the same list gives the same answer on every platform
    /// that has the same fonts.
    #[must_use]
    pub fn family(&self) -> &'static str {
        self.family
    }

    /// Shapes `text` at `size` and answers its buffer together with its widest
    /// line, in the buffer's own units.
    fn shape(&mut self, text: &str, size: f32, weight: u16) -> (Buffer, f32) {
        let metrics = Metrics::new(size, size * LINE_HEIGHT_SCALE);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        // A word wider than the card is truncated by the caller, so the buffer
        // is given room instead of a width to wrap at.
        buffer.set_size(
            &mut self.font_system,
            Some(MAX_LOGICAL_WIDTH * 8.0),
            Some(size * 4.0),
        );
        let attrs = Attrs::new()
            .family(Family::Name(self.family))
            .weight(cosmic_text::Weight(weight));
        buffer.set_text(
            &mut self.font_system,
            text,
            &attrs,
            Shaping::Advanced,
            Some(cosmic_text::Align::Left),
        );
        buffer.shape_until_scroll(&mut self.font_system, false);
        let width = buffer
            .layout_runs()
            .map(|run| run.line_w)
            .fold(0.0_f32, f32::max);
        (buffer, width)
    }

    /// The widest word on each page, in logical pixels, shaped so the answer is
    /// what will be painted.
    ///
    /// Every word is measured at the active row's weight: the heavier face is
    /// the wider one, so a card sized for it fits the plain rows too and the
    /// highlighted row is never the one that has to be cut.
    fn page_widths(&mut self, items: &[String], page_size: usize) -> Vec<f32> {
        items
            .chunks(page_size.max(1))
            .map(|page| {
                page.iter()
                    .map(|word| self.shape(word, FONT_SIZE, FONT_WEIGHT_ACTIVE).1)
                    .fold(0.0_f32, f32::max)
            })
            .collect()
    }

    /// The card's geometry for a view model, in logical pixels.
    fn layout(
        view: &CandidateViewModel,
        width_policy: WidthSizingPolicy,
        page_widths: &[f32],
    ) -> CardLayout {
        // The rail is a page count's business, not a page's: a one-page list
        // keeps the symmetric padding however many rows it has.
        let paged = view.has_pages();
        let rail = if paged { RIGHT_RAIL_WIDTH } else { 0.0 };
        let chrome =
            CARD_PADDING + ITEM_LEFT_PAD + INDEX_COL_WIDTH + INDEX_WORD_GAP + ITEM_RIGHT_PAD;
        let widest = match width_policy {
            WidthSizingPolicy::FitVisiblePage => {
                page_widths.get(view.page()).copied().unwrap_or(0.0)
            }
            WidthSizingPolicy::FitAllPages => page_widths.iter().copied().fold(0.0_f32, f32::max),
        };
        // A single word wider than the widest card is truncated, so the room
        // the word may use is what is left after the chrome and the rail.
        let widest = widest.min((MAX_LOGICAL_WIDTH - chrome - rail).max(16.0));
        let card_width = (chrome + widest + rail).clamp(MIN_LOGICAL_WIDTH, MAX_LOGICAL_WIDTH);
        let rows = view.visible_slice().len().max(1) as f32;
        let row_height = FONT_SIZE * LINE_HEIGHT_SCALE + ROW_VERTICAL_PAD * 2.0;
        let rows_height = rows * row_height + (rows - 1.0) * ROW_GAP;
        // The pager is one vertical stack and a page of one or two rows is
        // shorter than it. The card grows to the stack, so the dots and the
        // padding around them stay inside the bitmap: a paged card never
        // clips its rail, however short the page it is showing.
        let dots_height = if paged {
            page_dot_stack_height(view.total_pages(), view.page()) + CARD_PADDING * 2.0
        } else {
            0.0
        };
        let card_height = (CARD_PADDING * 2.0 + rows_height)
            .max(dots_height)
            .max(MIN_LOGICAL_HEIGHT);
        CardLayout {
            card_width,
            card_height,
            row_height,
            rows_height,
            // The room the word column really has, which is what a word is cut
            // to: the card's own width, not the width the words asked for.
            word_width: card_width - chrome - rail,
        }
    }

    /// Measures the card without painting it, which is what a caller that only
    /// wants to know where the window goes asks for.
    pub fn measure(&mut self, view: &CandidateViewModel, policy: WidthSizingPolicy) -> (f32, f32) {
        let widths = self.page_widths(view.items(), view.page_size());
        let layout = Self::layout(view, policy, &widths);
        (layout.card_width, layout.card_height)
    }

    /// Paints the card and answers the bitmap a shell blits.
    pub fn render(&mut self, view: &CandidateViewModel, options: RenderOptions) -> RenderedPopup {
        let scale = sanitized_scale(options.scale_factor);
        let palette = options.theme.palette();
        let widths = self.page_widths(view.items(), view.page_size());
        let layout = Self::layout(view, options.width_policy, &widths);

        let width_px = ((layout.card_width * scale).ceil() as u32).max(1);
        let height_px = ((layout.card_height * scale).ceil() as u32).max(1);
        let mut pixmap = Pixmap::new(width_px, height_px)
            .or_else(|| Pixmap::new(1, 1))
            .expect("a one-pixel bitmap is always allocatable");
        pixmap.fill(tiny_skia::Color::TRANSPARENT);

        // The card fills the bitmap: there is no shadow to leave room for, so
        // the pixels a shell blits are all card.
        let card = Rect::from_ltrb(
            0.0,
            0.0,
            layout.card_width * scale,
            layout.card_height * scale,
        )
        .or_else(|| Rect::from_ltrb(0.0, 0.0, 1.0, 1.0))
        .expect("a one-pixel card");

        paint_surface(&mut pixmap, card, palette, scale);

        let mut hit_regions = Vec::new();
        let mut canvas = Canvas {
            pixmap: &mut pixmap,
            font_system: &mut self.font_system,
            glyph_cache: &mut self.glyph_cache,
            palette,
            scale,
            family: self.family,
        };
        canvas.rows(card, view, layout, &mut hit_regions);
        // The dots go on after the rows, so the pager stays visible over the
        // active row's pill however close the pill comes to the rail.
        if view.has_pages() {
            canvas.page_dots(card, view, &mut hit_regions);
        }
        paint_border(&mut pixmap, card, palette, scale);

        RenderedPopup {
            width_px,
            height_px,
            logical_card_size: (layout.card_width, layout.card_height),
            card_inset_px: (0, 0),
            pixels_rgba: pixmap.data().to_vec(),
            hit_regions,
        }
    }
}

/// The first preferred family the system has, or the generic sans face when it
/// has none of them.
fn pick_family(font_system: &FontSystem) -> &'static str {
    for wanted in BENGALI_FAMILIES {
        let found = font_system.db().faces().any(|face| {
            face.families
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(wanted))
        });
        if found {
            return wanted;
        }
    }
    "sans-serif"
}

/// One paint pass: the bitmap, the shaper and the theme it draws in.
struct Canvas<'a> {
    pixmap: &'a mut Pixmap,
    font_system: &'a mut FontSystem,
    glyph_cache: &'a mut SwashCache,
    palette: Palette,
    scale: f32,
    family: &'static str,
}

impl Canvas<'_> {
    /// Shapes `text` at the card's scale.
    fn shape(&mut self, text: &str, size: f32, weight: u16) -> (Buffer, f32) {
        let metrics = Metrics::new(size, size * LINE_HEIGHT_SCALE);
        let mut buffer = Buffer::new(self.font_system, metrics);
        buffer.set_size(
            self.font_system,
            Some(MAX_LOGICAL_WIDTH * 8.0 * self.scale),
            Some(size * 4.0),
        );
        let attrs = Attrs::new()
            .family(Family::Name(self.family))
            .weight(cosmic_text::Weight(weight));
        buffer.set_text(
            self.font_system,
            text,
            &attrs,
            Shaping::Advanced,
            Some(cosmic_text::Align::Left),
        );
        buffer.shape_until_scroll(self.font_system, false);
        let width = buffer
            .layout_runs()
            .map(|run| run.line_w)
            .fold(0.0_f32, f32::max);
        (buffer, width)
    }

    /// Shapes a word that fits `max_width`, cutting it and adding an ellipsis
    /// when a single word is wider than the widest card.
    fn fitted(&mut self, text: &str, max_width: f32, size: f32, weight: u16) -> Buffer {
        let (buffer, width) = self.shape(text, size, weight);
        if width <= max_width {
            return buffer;
        }
        let mut cut: Vec<char> = text.chars().collect();
        while cut.len() > 1 {
            cut.pop();
            let mut candidate: String = cut.iter().collect();
            candidate.push('…');
            let (buffer, width) = self.shape(&candidate, size, weight);
            if width <= max_width {
                return buffer;
            }
        }
        self.shape("…", size, weight).0
    }

    /// Paints every row of the visible page and records where a click on each
    /// of them lands.
    fn rows(
        &mut self,
        card: Rect,
        view: &CandidateViewModel,
        layout: CardLayout,
        hit_regions: &mut Vec<HitRegion>,
    ) {
        let scale = self.scale;
        let row_height = layout.row_height * scale;
        let step = row_height + ROW_GAP * scale;
        let hovered = view.hovered_in_page();
        let rail = if view.has_pages() {
            RIGHT_RAIL_WIDTH * scale
        } else {
            0.0
        };
        // The rows are centred in the card, so a card that grew to fit the page
        // rail keeps the list in the middle instead of pinning it to the top.
        let rows_height = layout.rows_height * scale;
        let rows_top = card.top() + (card.height() - rows_height) / 2.0;
        let words = view.visible_slice();
        for (row, word) in words.iter().enumerate() {
            let top = rows_top + step * row as f32;
            // The row keeps the card's padding on its left and stops just
            // before the rail, so the pager keeps its own column and no word
            // runs under the dots.
            let row_rect = Rect::from_ltrb(
                card.left() + CARD_PADDING * scale,
                top,
                card.right() - CARD_PADDING * scale - rail,
                top + row_height,
            )
            .unwrap_or(card);
            let active = row == view.active_in_page();
            let fill_colour = if active {
                Some(self.palette.row_active)
            } else if hovered == Some(row) {
                Some(self.palette.row_hover)
            } else {
                None
            };
            if let Some(colour) = fill_colour {
                // A soft halo one pixel below the pill: the active row lifts
                // off the surface instead of sitting flat on it.
                if active {
                    if let Some(halo) = round_rect(
                        row_rect.left(),
                        row_rect.top() + scale,
                        row_rect.width(),
                        row_rect.height() + scale,
                        ROW_RADIUS * scale,
                    ) {
                        fill(self.pixmap, &halo, self.palette.row_shadow);
                    }
                }
                if let Some(path) = round_rect(
                    row_rect.left(),
                    row_rect.top(),
                    row_rect.width(),
                    row_rect.height(),
                    ROW_RADIUS * scale,
                ) {
                    fill(self.pixmap, &path, colour);
                }
            }
            hit_regions.push(HitRegion {
                target: HitTarget::Row(row),
                x: row_rect.left().round() as i32,
                y: row_rect.top().round() as i32,
                width: row_rect.width().round().max(1.0) as i32,
                height: row_rect.height().round().max(1.0) as i32,
            });

            // The index column: a fixed width, so the words line up however
            // many digits the page count has.
            let index_left = row_rect.left() + ITEM_LEFT_PAD * scale;
            let index_size = INDEX_FONT_SIZE * scale;
            let (index, _) = self.shape(&(row + 1).to_string(), index_size, INDEX_FONT_WEIGHT);
            let index_y = top + (row_height - index_size * LINE_HEIGHT_SCALE) / 2.0;
            paint_text(
                self.pixmap,
                &index,
                (index_left, index_y),
                self.palette.index,
                self.glyph_cache,
                self.font_system,
            );

            let word_left = index_left + (INDEX_COL_WIDTH + INDEX_WORD_GAP) * scale;
            let size = FONT_SIZE * scale;
            let weight = if active {
                FONT_WEIGHT_ACTIVE
            } else {
                FONT_WEIGHT
            };
            let buffer = self.fitted(word, layout.word_width * scale, size, weight);
            let word_y = top + (row_height - size * LINE_HEIGHT_SCALE) / 2.0;
            paint_text(
                self.pixmap,
                &buffer,
                (word_left, word_y),
                if active {
                    self.palette.text_active
                } else {
                    self.palette.text
                },
                self.glyph_cache,
                self.font_system,
            );

            // The pill on the left edge is what marks the row the keys would
            // commit, so it is painted over the capsule.
            if active {
                let pill = Rect::from_ltrb(
                    row_rect.left() + ACCENT_PILL_INSET * scale,
                    top + (row_height - ACCENT_PILL_HEIGHT * scale) / 2.0,
                    row_rect.left() + (ACCENT_PILL_INSET + ACCENT_PILL_WIDTH) * scale,
                    top + (row_height + ACCENT_PILL_HEIGHT * scale) / 2.0,
                );
                if let Some(pill) = pill {
                    if let Some(path) = round_rect(
                        pill.left(),
                        pill.top(),
                        pill.width(),
                        pill.height(),
                        pill.width() / 2.0,
                    ) {
                        fill(self.pixmap, &path, self.palette.accent);
                    }
                }
            }
        }
    }

    /// Paints the page dots in the right rail, and records where a click on one
    /// lands.
    ///
    /// The rail is only drawn when there is more than one page, so its presence
    /// is itself the signal that the list has somewhere to go.
    fn page_dots(
        &mut self,
        card: Rect,
        view: &CandidateViewModel,
        hit_regions: &mut Vec<HitRegion>,
    ) {
        let scale = self.scale;
        let pages = view.total_pages();
        let current = view.page();
        // The dots sit in the band the card keeps clear on its right: the row
        // stops at that band's inner edge, so the stack is centred in the
        // margin the reference card calls its right padding.
        let rail_left = card.right() - RIGHT_RAIL_MARGIN * scale;
        let centre_x = rail_left + RIGHT_RAIL_MARGIN * scale / 2.0;
        let dot = PAGE_DOT * scale;
        let active = PAGE_DOT_ACTIVE * scale;
        let gap = PAGE_DOT_GAP * scale;
        // The dots are one stack, centred in the card: the current page's pill
        // is as tall as it is, the others are circles.
        let height = |page: usize| if page == current { active } else { dot };
        let total: f32 = (0..pages).map(height).sum::<f32>() + gap * (pages - 1) as f32;
        let mut top = card.top() + (card.height() - total) / 2.0;
        for page in 0..pages {
            let tall = height(page);
            let rect = Rect::from_ltrb(centre_x - dot / 2.0, top, centre_x + dot / 2.0, top + tall);
            if let Some(rect) = rect {
                if let Some(path) = round_rect(
                    rect.left(),
                    rect.top(),
                    rect.width(),
                    rect.height(),
                    dot / 2.0,
                ) {
                    fill(
                        self.pixmap,
                        &path,
                        if page == current {
                            self.palette.accent
                        } else {
                            self.palette.dot
                        },
                    );
                }
                // A dot is small, so its click region is grown around it for
                // the pointer's sake; the gap keeps two regions apart. The
                // region is clipped to the bitmap, so a dot at either end of
                // the stack can never answer a click outside the card.
                let reach = (dot + gap / 2.0).max(12.0 * scale);
                let left = (centre_x - reach / 2.0).floor().max(0.0);
                let right = (centre_x + reach / 2.0)
                    .ceil()
                    .min(self.pixmap.width() as f32);
                let region_top = (top + tall / 2.0 - reach / 2.0).floor().max(0.0);
                let region_bottom = (top + tall / 2.0 + reach / 2.0)
                    .ceil()
                    .min(self.pixmap.height() as f32);
                if right > left && region_bottom > region_top {
                    hit_regions.push(HitRegion {
                        target: HitTarget::PageDot(page),
                        x: left as i32,
                        y: region_top as i32,
                        width: (right - left).max(1.0) as i32,
                        height: (region_bottom - region_top).max(1.0) as i32,
                    });
                }
            }
            top += tall + gap;
        }
    }
}

/// Draws the card's surface: one rounded rectangle under everything else.
fn paint_surface(pixmap: &mut Pixmap, card: Rect, palette: Palette, scale: f32) {
    if let Some(path) = round_rect(
        card.left(),
        card.top(),
        card.width(),
        card.height(),
        CARD_RADIUS * scale,
    ) {
        fill(pixmap, &path, palette.surface);
    }
}

/// Draws the hairline just inside the card's edge.
fn paint_border(pixmap: &mut Pixmap, card: Rect, palette: Palette, scale: f32) {
    let width = scale.max(1.0);
    let half = width / 2.0;
    let path = round_rect(
        card.left() + half,
        card.top() + half,
        card.width() - width,
        card.height() - width,
        (CARD_RADIUS * scale - half).max(0.0),
    );
    if let Some(path) = path {
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(
            palette.border.r,
            palette.border.g,
            palette.border.b,
            palette.border.a,
        );
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

/// A coloured shape, composited over the transparent bitmap beneath it.
fn fill(pixmap: &mut Pixmap, path: &Path, color: Rgba) {
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(color.r, color.g, color.b, color.a);
    paint.blend_mode = BlendMode::SourceOver;
    paint.anti_alias = true;
    pixmap.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
}

/// Draws shaped glyphs onto the pixmap, with their positions given in the
/// buffer's own units.
fn paint_text(
    pixmap: &mut Pixmap,
    buffer: &Buffer,
    origin: (f32, f32),
    color: Rgba,
    glyph_cache: &mut SwashCache,
    font_system: &mut FontSystem,
) {
    for run in buffer.layout_runs() {
        for glyph in run.glyphs {
            let physical = glyph.physical((0.0, 0.0), 1.0);
            let Some(image) = glyph_cache.get_image(font_system, physical.cache_key) else {
                continue;
            };
            if image.placement.width == 0 || image.placement.height == 0 {
                continue;
            }
            let left = origin.0 + physical.x as f32 + image.placement.left as f32;
            let top = origin.1 + run.line_y + physical.y as f32 - image.placement.top as f32;
            match image.content {
                SwashContent::Color => {
                    blit_colour(pixmap, image, left.round() as i32, top.round() as i32);
                }
                // Coverage, subpixel or not, is a mask: the card is drawn
                // opaque-on-transparent, so an averaged channel is right.
                SwashContent::Mask | SwashContent::SubpixelMask => {
                    blit_mask(
                        pixmap,
                        image,
                        left.round() as i32,
                        top.round() as i32,
                        color,
                    );
                }
            }
        }
    }
}

/// The byte offset of a pixel, if it is inside a bitmap of this size.
fn pixel_index(width: u32, height: u32, x: i32, y: i32) -> Option<usize> {
    if x < 0 || y < 0 || (x as u32) >= width || (y as u32) >= height {
        return None;
    }
    Some((y as usize * width as usize + x as usize) * 4)
}

/// Composites an 8-bit coverage mask in `color` onto the pixmap.
fn blit_mask(
    pixmap: &mut Pixmap,
    image: &cosmic_text::SwashImage,
    origin_x: i32,
    origin_y: i32,
    color: Rgba,
) {
    let width = image.placement.width as usize;
    let height = image.placement.height;
    let raw = image.data.as_slice();
    // A mask is one byte a pixel; a subpixel mask is three, and the average of
    // the three is what one colour can show.
    let channels = if image.content == SwashContent::SubpixelMask {
        3
    } else {
        1
    };
    let (pixmap_width, pixmap_height) = (pixmap.width(), pixmap.height());
    let destination = pixmap.data_mut();
    for row in 0..height as usize {
        for column in 0..width {
            let x = origin_x + column as i32;
            let y = origin_y + row as i32;
            let Some(index) = pixel_index(pixmap_width, pixmap_height, x, y) else {
                continue;
            };
            let offset = (row * width + column) * channels;
            let Some(slice) = raw.get(offset..offset + channels) else {
                continue;
            };
            let coverage =
                slice.iter().map(|channel| u16::from(*channel)).sum::<u16>() / channels as u16;
            if coverage == 0 {
                continue;
            }
            cover(&mut destination[index..index + 4], color, coverage as u8);
        }
    }
}

/// Copies an emoji's own colour coverage onto the pixmap.
fn blit_colour(pixmap: &mut Pixmap, image: &cosmic_text::SwashImage, origin_x: i32, origin_y: i32) {
    let width = image.placement.width as usize;
    let height = image.placement.height;
    let raw = image.data.as_slice();
    let (pixmap_width, pixmap_height) = (pixmap.width(), pixmap.height());
    let destination = pixmap.data_mut();
    for row in 0..height as usize {
        for column in 0..width {
            let x = origin_x + column as i32;
            let y = origin_y + row as i32;
            let Some(index) = pixel_index(pixmap_width, pixmap_height, x, y) else {
                continue;
            };
            let offset = (row * width + column) * 4;
            let Some(slice) = raw.get(offset..offset + 4) else {
                continue;
            };
            let colour = Rgba::new(slice[0], slice[1], slice[2], slice[3]);
            if colour.a == 0 {
                continue;
            }
            cover(&mut destination[index..index + 4], colour, colour.a);
        }
    }
}

/// Puts `color` at `coverage/255` opacity over one premultiplied pixel.
///
/// Premultiplied source-over, which is the blend a glyph wants: the ink is
/// stored at its own opacity over whatever the card already put down.
fn cover(pixel: &mut [u8], color: Rgba, coverage: u8) {
    let source_alpha = u32::from(color.a) * u32::from(coverage) / 255;
    let out_alpha = source_alpha + u32::from(pixel[3]) * (255 - source_alpha) / 255;
    for (index, channel) in [color.r, color.g, color.b].into_iter().enumerate() {
        let ink = u32::from(channel) * source_alpha / 255;
        let under = u32::from(pixel[index]) * (255 - source_alpha) / 255;
        pixel[index] = (ink + under).min(255) as u8;
    }
    pixel[3] = out_alpha.min(255) as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|word| (*word).to_owned()).collect()
    }

    fn view(list: &[&str], active: usize) -> CandidateViewModel {
        let mut view = CandidateViewModel::new();
        view.set_items(words(list), active);
        view
    }

    fn eighteen() -> Vec<String> {
        (1..=18).map(|index| format!("শব্দ{index}")).collect()
    }

    #[test]
    fn the_width_follows_the_shaped_words() {
        let mut renderer = CandidateRenderer::new();
        let short = renderer.render(&view(&["আ", "ল"], 0), RenderOptions::new(ThemeMode::Light));
        let long = renderer.render(
            &view(&["বিশ্ববিদ্যালয়সমূহ", "সংবিধানসম্মতভাবে"], 0),
            RenderOptions::new(ThemeMode::Light),
        );
        assert!(
            long.logical_card_size.0 > short.logical_card_size.0 + 40.0,
            "short {} long {}",
            short.logical_card_size.0,
            long.logical_card_size.0
        );
        assert!(short.logical_card_size.0 >= MIN_LOGICAL_WIDTH);
        assert!(long.logical_card_size.0 <= MAX_LOGICAL_WIDTH);
    }

    #[test]
    fn the_height_follows_the_visible_rows() {
        let mut renderer = CandidateRenderer::new();
        let two = renderer.render(&view(&["আ", "ল"], 0), RenderOptions::new(ThemeMode::Light));
        let six = renderer.render(
            &view(&["আ", "ল", "আম", "আমি", "আলো", "আমার"], 0),
            RenderOptions::new(ThemeMode::Light),
        );
        assert!(six.logical_card_size.1 > two.logical_card_size.1 * 2.0);
        // Six rows is one page, so the card is exactly six rows tall.
        let row = FONT_SIZE * LINE_HEIGHT_SCALE + ROW_VERTICAL_PAD * 2.0;
        let expected = CARD_PADDING * 2.0 + 6.0 * row + 5.0 * ROW_GAP;
        assert!((six.logical_card_size.1 - expected).abs() < 0.01);
    }

    #[test]
    fn a_word_wider_than_the_card_is_truncated_not_overflowed() {
        let mut renderer = CandidateRenderer::new();
        let long = "বিশ্ববিদ্যালয়সমূহসংবিধানসম্মতভাবেঅতিরিক্তলম্বাশব্দ";
        let popup = renderer.render(&view(&[long], 0), RenderOptions::new(ThemeMode::Light));
        assert!(popup.logical_card_size.0 <= MAX_LOGICAL_WIDTH);
        assert!(popup.width_px > 0);
    }

    #[test]
    fn the_bitmap_is_premultiplied_in_both_themes() {
        let mut renderer = CandidateRenderer::new();
        for theme in [ThemeMode::Light, ThemeMode::Dark] {
            let popup = renderer.render(&view(&["আলো", "আমার"], 0), RenderOptions::new(theme));
            assert_eq!(
                popup.pixels_rgba.len(),
                popup.width_px as usize * popup.height_px as usize * 4
            );
            for pixel in popup.pixels_rgba.chunks_exact(4) {
                assert!(
                    pixel[0] <= pixel[3] && pixel[1] <= pixel[3] && pixel[2] <= pixel[3],
                    "{theme:?} pixel {pixel:?} is not premultiplied"
                );
            }
        }
    }

    /// Counts the pixels of the first row's word column that carry ink, which
    /// is any pixel more opaque than the card's own surface.
    fn ink_pixels(popup: &RenderedPopup, surface_alpha: u8) -> usize {
        let inset = popup.card_inset_px;
        let left =
            inset.0 + (CARD_PADDING + ITEM_LEFT_PAD + INDEX_COL_WIDTH + INDEX_WORD_GAP) as i32;
        let top = inset.1 + CARD_PADDING as i32;
        let mut ink = 0;
        for y in top..top + 34 {
            for x in left..left + 120 {
                if let Some(pixel) = popup.pixel(x as u32, y as u32) {
                    if pixel[3] > surface_alpha {
                        ink += 1;
                    }
                }
            }
        }
        ink
    }

    #[test]
    fn bengali_glyphs_leave_ink_on_the_card() {
        let mut renderer = CandidateRenderer::new();
        for word in ["আলো", "আমহাঁড়ি", "অমর্ত্য", "অ্যাম্বার"]
        {
            let popup = renderer.render(&view(&[word], 0), RenderOptions::new(ThemeMode::Light));
            let ink = ink_pixels(&popup, Palette::LIGHT.surface.a);
            assert!(ink > 20, "{word} left {ink} ink pixels");
        }
    }

    /// Counts the pixels of one row that carry ink, which is any pixel fully
    /// opaque: the card's surface and hairline are translucent, and a row that
    /// is not the active one has no pill to count.
    fn ink_in_row(popup: &RenderedPopup, row: usize) -> usize {
        let region = popup
            .hit_regions
            .iter()
            .find(|region| region.target == HitTarget::Row(row))
            .expect("the row has a region");
        let mut ink = 0;
        for y in region.y..region.y + region.height {
            for x in region.x..region.x + region.width {
                if let Some(pixel) = popup.pixel(x as u32, y as u32) {
                    if pixel[3] >= 254 {
                        ink += 1;
                    }
                }
            }
        }
        ink
    }

    #[test]
    fn a_mixed_bengali_and_english_list_draws_both_rows() {
        // R-D40 puts the raw keys on row two, so every phonetic card is a mixed
        // list. The renderer has one family for both scripts, and it must paint
        // the Latin row as readily as the Bengali one.
        let mut renderer = CandidateRenderer::new();
        let mixed = renderer.render(
            &view(&["আমি", "ami", "আমির"], 0),
            RenderOptions::new(ThemeMode::Dark),
        );
        assert!(ink_in_row(&mixed, 0) > 20, "the Bengali row is drawn");
        assert!(ink_in_row(&mixed, 1) > 8, "the English row is drawn");
        assert!(ink_in_row(&mixed, 2) > 20, "the third row is drawn");

        // The width follows the widest row, so an English word wider than the
        // Bengali one widens the card instead of being clipped.
        let short = renderer.render(
            &view(&["আমি", "ami"], 0),
            RenderOptions::new(ThemeMode::Dark),
        );
        let wide = renderer.render(
            &view(&["আমি", "BangladeshiKeyboard"], 0),
            RenderOptions::new(ThemeMode::Dark),
        );
        assert!(
            wide.logical_card_size.0 > short.logical_card_size.0,
            "{} vs {}",
            wide.logical_card_size.0,
            short.logical_card_size.0
        );
        // Adding a row does not disturb the geometry of the others: the English
        // row sits inside the card in both shapes.
        for (popup, rows) in [(&mixed, 3usize), (&short, 2), (&wide, 2)] {
            assert_eq!(
                popup
                    .hit_regions
                    .iter()
                    .filter(|region| matches!(region.target, HitTarget::Row(_)))
                    .count(),
                rows
            );
            let second = popup
                .hit_regions
                .iter()
                .find(|region| region.target == HitTarget::Row(1))
                .expect("row two");
            assert!(second.x >= 0 && second.y >= 0);
            assert!(second.x + second.width <= popup.width_px as i32);
            assert!(second.y + second.height <= popup.height_px as i32);
        }
    }

    #[test]
    fn a_word_never_runs_past_the_card_edge() {
        let mut renderer = CandidateRenderer::new();
        for word in [
            "আলো",
            "আমহাঁড়ি",
            "অমর্ত্য",
            "অ্যাম্বার",
            "বিশ্ববিদ্যালয়সমূহ",
            "সংবিধানসম্মতভাবে",
        ] {
            let popup = renderer.render(&view(&[word], 0), RenderOptions::new(ThemeMode::Light));
            let right = popup.card_inset_px.0 + popup.logical_card_size.0.round() as i32;
            let mut rightmost = 0;
            for y in 0..popup.height_px {
                for x in 0..popup.width_px {
                    if let Some(pixel) = popup.pixel(x, y) {
                        // Only the ink is fully opaque; the surface and its
                        // hairline are translucent.
                        if pixel[3] >= 254 {
                            rightmost = rightmost.max(x as i32);
                        }
                    }
                }
            }
            assert!(
                rightmost < right,
                "{word}: ink reaches {rightmost}, the card ends at {right}"
            );
        }
    }

    #[test]
    fn a_row_reaches_the_rail_but_never_the_dots() {
        let mut renderer = CandidateRenderer::new();
        let mut many = CandidateViewModel::new();
        many.set_items(eighteen(), 0);
        // A paged card gives the dots their own narrow column on the right, so
        // a row ends just before it and never runs under a dot.
        let popup = renderer.render(&many, RenderOptions::new(ThemeMode::Dark));
        assert!(
            popup
                .hit_regions
                .iter()
                .any(|region| matches!(region.target, HitTarget::PageDot(_))),
            "the paged card draws its rail"
        );
        let left = CARD_PADDING.round() as i32;
        let right = popup.width_px as i32 - (CARD_PADDING + RIGHT_RAIL_WIDTH).round() as i32;
        for region in popup
            .hit_regions
            .iter()
            .filter(|region| matches!(region.target, HitTarget::Row(_)))
        {
            assert_eq!(region.x, left, "row starts at the card's padding");
            assert_eq!(region.x + region.width, right, "row ends at the rail");
        }
        // The rail is narrow: the row reaches nearly the card's edge.
        assert!(popup.width_px as i32 - right <= 20);
        // The word starts right after its number, not a column away.
        let index_left = left as f32 + ITEM_LEFT_PAD;
        let word_left = index_left + INDEX_COL_WIDTH + INDEX_WORD_GAP;
        assert!(word_left - index_left <= 18.0);
    }

    #[test]
    fn the_page_rail_appears_only_with_more_than_one_page() {
        let mut renderer = CandidateRenderer::new();
        let one = renderer.render(
            &view(&["আ", "ল", "আম"], 0),
            RenderOptions::new(ThemeMode::Light),
        );
        let dots = |popup: &RenderedPopup| {
            popup
                .hit_regions
                .iter()
                .filter(|region| matches!(region.target, HitTarget::PageDot(_)))
                .count()
        };
        assert_eq!(dots(&one), 0);
        assert_eq!(
            one.hit_regions
                .iter()
                .filter(|region| matches!(region.target, HitTarget::Row(_)))
                .count(),
            3
        );

        let mut many = CandidateViewModel::new();
        many.set_items(eighteen(), 0);
        let popup = renderer.render(&many, RenderOptions::new(ThemeMode::Light));
        assert_eq!(dots(&popup), many.total_pages());
        assert_eq!(dots(&popup), 3);
        assert_eq!(
            popup
                .hit_regions
                .iter()
                .filter(|region| matches!(region.target, HitTarget::Row(_)))
                .count(),
            6
        );
    }

    #[test]
    fn a_short_page_keeps_every_page_dot_inside_the_card() {
        let mut renderer = CandidateRenderer::new();
        // One item and two items on a page whose list still has several pages:
        // the shape that showed a clipped rail and a cramped card.
        for (items, short_page) in [(7usize, 1usize), (8, 2), (13, 1), (40, 4)] {
            let mut view = CandidateViewModel::new();
            view.set_items((1..=items).map(|index| format!("শব্দ{index}")).collect(), 0);
            let pages = view.total_pages();
            assert!(pages > 1, "{items} items must page");
            view.go_to_page(pages - 1);
            assert_eq!(view.visible_slice().len(), short_page);

            let popup = renderer.render(&view, RenderOptions::new(ThemeMode::Dark));
            let (width, height) = (popup.width_px as i32, popup.height_px as i32);
            let dots: Vec<&HitRegion> = popup
                .hit_regions
                .iter()
                .filter(|region| matches!(region.target, HitTarget::PageDot(_)))
                .collect();
            assert_eq!(dots.len(), pages, "every page keeps its dot");
            for dot in &dots {
                assert!(dot.x >= 0 && dot.y >= 0, "{dot:?} starts outside the card");
                assert!(
                    dot.x + dot.width <= width && dot.y + dot.height <= height,
                    "{dot:?} ends outside the {width}x{height} card"
                );
            }
            // The rail itself fits, with the card's padding above and below it.
            let stack = page_dot_stack_height(pages, view.page());
            assert!(
                popup.logical_card_size.1 >= stack + CARD_PADDING * 2.0 - 0.01,
                "the card is {} tall but its rail needs {stack}",
                popup.logical_card_size.1
            );
            // The rows are inside the card too, on a page that made it grow.
            for row in popup
                .hit_regions
                .iter()
                .filter(|region| matches!(region.target, HitTarget::Row(_)))
            {
                assert!(row.y + row.height <= height, "{row:?} runs past the card");
            }
            // Every dot is painted: its centre pixel carries the dot or accent
            // colour, not the transparent bitmap.
            for page in 0..pages {
                let dot = popup
                    .hit_regions
                    .iter()
                    .find(|region| region.target == HitTarget::PageDot(page))
                    .expect("the dot has a region");
                let pixel = popup
                    .pixel(
                        (dot.x + dot.width / 2) as u32,
                        (dot.y + dot.height / 2) as u32,
                    )
                    .expect("the region is inside the bitmap");
                assert!(pixel[3] > 0, "page {page} has no painted dot");
            }
        }
    }

    #[test]
    fn a_paged_card_keeps_the_reference_rail_margin() {
        // The reference card keeps 18 px between the end of a row and the
        // card's right edge; this design keeps the same band, narrow enough
        // that a row reaches almost the edge and wide enough that no word runs
        // under the dots.
        assert!(
            (18.0..=26.0).contains(&RIGHT_RAIL_MARGIN),
            "the rail margin is {RIGHT_RAIL_MARGIN}"
        );
        let mut renderer = CandidateRenderer::new();
        let mut view = CandidateViewModel::new();
        view.set_items(eighteen(), 0);
        let popup = renderer.render(&view, RenderOptions::new(ThemeMode::Light));
        let row = popup
            .hit_regions
            .iter()
            .find(|region| matches!(region.target, HitTarget::Row(_)))
            .expect("a paged card has rows");
        assert_eq!(
            popup.width_px as i32 - (row.x + row.width),
            RIGHT_RAIL_MARGIN.round() as i32
        );
    }

    #[test]
    fn a_click_in_the_rail_names_a_page_and_a_click_on_a_row_names_the_row() {
        let mut renderer = CandidateRenderer::new();
        let mut many = CandidateViewModel::new();
        many.set_items(eighteen(), 0);
        let popup = renderer.render(&many, RenderOptions::new(ThemeMode::Light));
        let dot = popup
            .hit_regions
            .iter()
            .find(|region| region.target == HitTarget::PageDot(1))
            .expect("the second page has a dot");
        assert_eq!(
            popup.hit_test(dot.x + dot.width / 2, dot.y + dot.height / 2),
            Some(HitTarget::PageDot(1))
        );
        let row = popup
            .hit_regions
            .iter()
            .find(|region| region.target == HitTarget::Row(2))
            .expect("the third row is clickable");
        assert_eq!(
            popup.hit_test(row.x + 4, row.y + row.height / 2),
            Some(HitTarget::Row(2))
        );
        // Above the first row is card padding, not a clickable row.
        assert_eq!(popup.hit_test(1, 1), None);
    }

    #[test]
    fn the_bgra_copy_swaps_only_the_colour_channels() {
        let mut renderer = CandidateRenderer::new();
        let popup = renderer.render(&view(&["আলো"], 0), RenderOptions::new(ThemeMode::Dark));
        let bgra = popup.to_premultiplied_bgra();
        assert_eq!(bgra.len(), popup.pixels_rgba.len());
        for (rgba, bgra) in popup.pixels_rgba.chunks_exact(4).zip(bgra.chunks_exact(4)) {
            assert_eq!(
                [bgra[0], bgra[1], bgra[2], bgra[3]],
                [rgba[2], rgba[1], rgba[0], rgba[3]]
            );
        }
    }

    #[test]
    fn the_card_scales_with_the_monitor() {
        let mut renderer = CandidateRenderer::new();
        let one = renderer.render(&view(&["আলো"], 0), RenderOptions::new(ThemeMode::Light));
        let two = renderer.render(
            &view(&["আলো"], 0),
            RenderOptions::new(ThemeMode::Light).with_scale(2.0),
        );
        assert!((two.logical_card_size.0 - one.logical_card_size.0).abs() < 0.01);
        assert!(two.width_px >= one.width_px * 2 - 2);
        assert_eq!(two.card_inset_px.0, 0);
        // The card fills the bitmap, so the scale grows the pixels, not a
        // margin around them.
        assert_eq!(two.width_px, (one.logical_card_size.0 * 2.0).ceil() as u32);
    }

    #[test]
    fn a_broken_scale_still_paints_a_card() {
        let mut renderer = CandidateRenderer::new();
        for scale in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let popup = renderer.render(
                &view(&["আ"], 0),
                RenderOptions::new(ThemeMode::Light).with_scale(scale),
            );
            assert!(popup.width_px > 0 && popup.height_px > 0);
        }
    }

    #[test]
    fn the_widest_page_decides_a_fixed_width_card() {
        let mut renderer = CandidateRenderer::new();
        let mut many = CandidateViewModel::new();
        many.set_items(eighteen(), 0);
        let fixed =
            RenderOptions::new(ThemeMode::Light).with_policy(WidthSizingPolicy::FitAllPages);
        let first = renderer.render(&many, fixed);
        many.go_to_page(1);
        let second = renderer.render(&many, fixed);
        assert!((first.logical_card_size.0 - second.logical_card_size.0).abs() < 0.01);
    }
}
