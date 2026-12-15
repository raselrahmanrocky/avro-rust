//! Rasterising a vector skin, one asset at a time (`docs/SKIN_FORMAT.md` §4).
//!
//! The tree is parsed **once**; a render touches one small pixmap of exactly the
//! asset's size at the requested integer scale. Nothing here renders the sheet:
//! a 4096×4096 skin whose bar is 285×30 costs a 285×30 pixmap, which is the
//! difference between a skin directory a user can install and a four-gigabyte
//! allocation per repaint.
//!
//! The type is pure on purpose — no Slint, no cache, no I/O after `load` — so a
//! test can rasterise on a machine with no display and the controller can own
//! the cache without the renderer knowing it exists.
//!
//! Colours are `tiny-skia`'s premultiplied RGBA8, returned unchanged: the bytes
//! go straight to Slint's `Image::from_rgba8_premultiplied`, and any conversion
//! on the way would be a place for the bar to disagree with `skin diff`.

use resvg::tiny_skia;
use resvg::usvg;

use crate::skin::manifest::{self, Manifest};
use crate::skin::{AssetDecl, AssetKind, ButtonDecl, LabelStyle, Limits, Rect, SkinError, State};

/// A rasterised asset: premultiplied RGBA8, row-major, `width * height * 4`
/// bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    /// Width in device pixels.
    pub width: u32,
    /// Height in device pixels.
    pub height: u32,
    /// Premultiplied RGBA8, exactly as `tiny-skia` produced it.
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    /// The pixel at `(x, y)`, as premultiplied RGBA.
    ///
    /// `None` outside the image, which keeps a test from indexing out of bounds
    /// while still letting it ask a careless question.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = ((y * self.width + x) * 4) as usize;
        let slice = self.pixels.get(at..at + 4)?;
        Some([slice[0], slice[1], slice[2], slice[3]])
    }
}

/// A cheap fingerprint of a picture's premultiplied bytes.
///
/// Not a checksum for integrity: it is a number two runs can compare, and it is
/// what the golden fixtures and the picker's thumbnail check use. It lives here,
/// under `skin`, rather than in the bar, because the golden tests must run with
/// `--features skin` and no display.
#[must_use]
pub fn fingerprint(image: &RgbaImage) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in &image.pixels {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    // Dimensions are part of the identity: a 2x1 and a 1x2 picture with the same
    // bytes are different pictures.
    hash ^= u64::from(image.width) << 32 | u64::from(image.height);
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}
/// What to draw: a control, one of its states, and — for the keyboard-mode
/// button only — the label string it is showing.
///
/// The label is part of the identity, not a decoration: the mode button's picture
/// depends on it, and two strings mean two different tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetRef<'a> {
    /// One of the nine button ids, or `background` / `preview`.
    pub id: &'a str,
    /// Which state the control is in.
    pub state: State,
    /// The label string, for `keyboard-mode`; `None` for everything else.
    pub label: Option<&'a str>,
}

impl<'a> AssetRef<'a> {
    /// An asset reference.
    #[must_use]
    pub fn new(id: &'a str, state: State, label: Option<&'a str>) -> Self {
        Self { id, state, label }
    }
}

/// A parsed vector skin: one SVG tree, one validated manifest.
#[derive(Debug)]
pub struct VectorSkin {
    tree: usvg::Tree,
    manifest: Manifest,
    /// The most device pixels one asset may rasterise to, fixed at load time.
    ///
    /// It is a property of the skin rather than an argument of
    /// [`render_asset`](Self::render_asset) so that rendering stays a pure
    /// function of the asset and the scale; changing the budget means loading
    /// the skin again.
    pixel_budget: u64,
}

impl VectorSkin {
    /// Parses and validates a vector skin.
    ///
    /// The manifest is validated **before** `usvg` sees the bytes on purpose.
    /// `usvg` is not a validator: it skips an `<image>` (the `raster-images`
    /// feature is off), applies `<style>` through `simplecss`, and builds its
    /// tree by recursion, so "it rendered" would be no proof of anything. The
    /// manifest pass is the one that decides what a skin may contain.
    ///
    /// # Errors
    ///
    /// Every rejection in [`manifest::parse`](crate::skin::manifest) and, on top
    /// of those, an artwork document `usvg` cannot read, or one whose own size
    /// disagrees with the manifest's canvas.
    pub fn load(bytes: &[u8], limits: &Limits) -> Result<Self, SkinError> {
        let manifest = manifest::parse(bytes, limits)?;
        // No external file, no network, no font loading: a skin is self-contained.
        let options = usvg::Options {
            resources_dir: None,
            dpi: 96.0,
            ..usvg::Options::default()
        };
        let tree = usvg::Tree::from_data(bytes, &options).map_err(|error| {
            SkinError::Malformed(format!("the artwork could not be parsed: {error}"))
        })?;
        let size = tree.size();
        let width = size.width().round();
        let height = size.height().round();
        if width != manifest.canvas.0 as f32 || height != manifest.canvas.1 as f32 {
            return Err(SkinError::BadCanvas(format!(
                "the artwork is {width}x{height} but the manifest says {}x{}",
                manifest.canvas.0, manifest.canvas.1,
            )));
        }
        Ok(Self {
            tree,
            manifest,
            pixel_budget: limits.max_pixels,
        })
    }

    /// The bar's logical size, from `<avro:bar>`.
    #[must_use]
    pub fn bar_size(&self) -> (u32, u32) {
        self.manifest.bar
    }

    /// The sheet canvas, from the root `<svg>`.
    #[must_use]
    pub fn canvas(&self) -> (u32, u32) {
        self.manifest.canvas
    }

    /// Every declared picture, in a stable order: the backdrop, then each
    /// control's states in the document's order, then the preview.
    pub fn assets(&self) -> impl Iterator<Item = &AssetDecl> {
        self.manifest.assets.iter()
    }

    /// Every declared control, in document order.
    #[must_use]
    pub fn buttons(&self) -> &[ButtonDecl] {
        &self.manifest.buttons
    }

    /// One control's geometry, if the skin declares it.
    #[must_use]
    pub fn button(&self, id: &str) -> Option<&ButtonDecl> {
        self.manifest.buttons.iter().find(|button| button.id == id)
    }

    /// The live-text fallback's style (`docs/SKIN_FORMAT.md` §3.5, rule 3).
    #[must_use]
    pub fn label_style(&self) -> &LabelStyle {
        &self.manifest.label
    }

    /// The picker thumbnail's rectangle, when the skin declares one.
    #[must_use]
    pub fn preview(&self) -> Option<Rect> {
        self.manifest.preview
    }

    /// The display name from inside the file.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.manifest.name.as_deref()
    }

    /// The designer from inside the file.
    #[must_use]
    pub fn designer(&self) -> Option<&str> {
        self.manifest.designer.as_deref()
    }

    /// The comment from inside the file.
    #[must_use]
    pub fn comment(&self) -> Option<&str> {
        self.manifest.comment.as_deref()
    }

    /// The picture this reference names, if the skin declares one.
    ///
    /// The order is the format's (`docs/SKIN_FORMAT.md` §3.5) as far as a single
    /// rectangle can go: the state's own tile, then the rest tile (an absent
    /// `over`/`down` falls back to `normal`), then the state's plate, then the
    /// rest plate. The layered forms — plate plus glyph art, plate plus live text
    /// — are two rectangles and are the bar's to compose; it reaches them through
    /// [`assets`](Self::assets).
    #[must_use]
    pub fn asset(&self, asset: &AssetRef<'_>) -> Option<&AssetDecl> {
        // The two sheet-wide pictures are their own kind, not a state of a
        // control, so they are matched before the tile/plate ladder.
        if asset.id == "background" {
            return self
                .manifest
                .assets
                .iter()
                .find(|decl| decl.kind == AssetKind::Background);
        }
        if asset.id == "preview" {
            return self
                .manifest
                .assets
                .iter()
                .find(|decl| decl.kind == AssetKind::Preview);
        }
        let wanted = |decl: &&AssetDecl| decl.id == asset.id;
        self.manifest
            .assets
            .iter()
            .filter(wanted)
            .find(|decl| {
                matches!(&decl.kind, AssetKind::Tile { state, label }
                    if *state == asset.state && label.as_deref() == asset.label)
            })
            .or_else(|| {
                self.manifest.assets.iter().filter(wanted).find(|decl| {
                    matches!(&decl.kind, AssetKind::Tile { state, label }
                            if *state == State::Normal && label.as_deref() == asset.label)
                })
            })
            .or_else(|| {
                self.manifest
                    .assets
                    .iter()
                    .filter(wanted)
                    .find(|decl| {
                        matches!(&decl.kind, AssetKind::Plate { state } if *state == asset.state)
                    })
            })
            .or_else(|| {
                self.manifest
                    .assets
                    .iter()
                    .filter(wanted)
                    .find(|decl| {
                        matches!(&decl.kind, AssetKind::Plate { state } if *state == State::Normal)
                    })
            })
    }

    /// Rasterises the picture a reference names.
    ///
    /// # Errors
    ///
    /// [`SkinError::MissingAsset`] when the skin declares nothing for the
    /// reference, and [`SkinError::BadScale`] for a scale of zero. A scale of
    /// one is 1×, two is 2×: there is no fractional scale, because a fractional
    /// scale would need a resample that the determinism contract forbids.
    pub fn render(&self, asset: &AssetRef<'_>, scale: u32) -> Result<RgbaImage, SkinError> {
        let decl = self.asset(asset).ok_or_else(|| {
            SkinError::MissingAsset(format!(
                "{} ({}, {})",
                asset.id,
                asset.state.as_str(),
                asset.label.unwrap_or("-"),
            ))
        })?;
        self.render_asset(decl, scale)
    }

    /// Rasterises exactly the rectangle a declaration names.
    ///
    /// This is the primitive: [`render`](Self::render) resolves a reference to a
    /// declaration and calls this, `skin check` renders every declaration, and
    /// the bar's layered mode composition renders a plate and its glyph art
    /// through it.
    ///
    /// # Errors
    ///
    /// [`SkinError::BadScale`] for a scale of zero, and
    /// [`SkinError::BadRect`] when `w × scale` or `h × scale` overflows, when the
    /// result costs more than the skin's pixel budget, or when the pixmap cannot
    /// be allocated.
    pub fn render_asset(&self, asset: &AssetDecl, scale: u32) -> Result<RgbaImage, SkinError> {
        if scale == 0 {
            return Err(SkinError::BadScale(scale));
        }
        let width = asset
            .rect
            .w
            .checked_mul(scale)
            .ok_or_else(|| SkinError::BadRect {
                what: format!("{} at scale {scale}", asset.id),
                why: String::from("width x scale overflows"),
            })?;
        let height = asset
            .rect
            .h
            .checked_mul(scale)
            .ok_or_else(|| SkinError::BadRect {
                what: format!("{} at scale {scale}", asset.id),
                why: String::from("height x scale overflows"),
            })?;
        // The pixel budget is checked before the allocation, not after: a
        // 4096x4096 asset at scale 4 is 604 MiB, and the point of the limit is
        // that the allocator never sees the request.
        let pixels = u64::from(width) * u64::from(height);
        if pixels > self.pixel_budget {
            return Err(SkinError::BadRect {
                what: format!("{} at scale {scale}", asset.id),
                why: format!(
                    "{width}x{height} is {pixels} pixels; the budget is {}",
                    self.pixel_budget,
                ),
            });
        }
        let mut pixmap =
            tiny_skia::Pixmap::new(width, height).ok_or_else(|| SkinError::BadRect {
                what: format!("{} at scale {scale}", asset.id),
                why: format!("a {width}x{height} pixmap could not be allocated"),
            })?;
        // The size is the contract: a pixmap that is not exactly the asset at
        // this scale would make Slint resample it, which is how a pixel-exact
        // bar goes soft.
        debug_assert_eq!(
            (pixmap.width(), pixmap.height()),
            (width, height),
            "the pixmap must be exactly w*scale x h*scale",
        );

        let scale = scale as f32;
        // Integer-valued on purpose: the asset rect maps to the origin, and the
        // only factor is the device scale (spec §4, rule 2).
        let transform = tiny_skia::Transform::from_row(
            scale,
            0.0,
            0.0,
            scale,
            -(asset.rect.x as f32) * scale,
            -(asset.rect.y as f32) * scale,
        );
        resvg::render(&self.tree, transform, &mut pixmap.as_mut());
        Ok(RgbaImage {
            width,
            height,
            pixels: pixmap.take(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::{AssetKind, Limits, Rect, State};

    /// The eight non-mode buttons, all sharing one 16x16 cell so the fixture can
    /// be a single piece of artwork. Overlapping controls are legal in the
    /// format; the bar's positions come from the skin, not from this fixture.
    const BUTTONS: &str = r##"
      <avro:button id="avro-icon" x="0" y="0" w="16" h="16" normal="0,0,16,16"/>
      <avro:button id="keyboard-layout" x="0" y="0" w="16" h="16" normal="0,0,16,16"/>
      <avro:button id="layout-viewer" x="0" y="0" w="16" h="16" normal="0,0,16,16"/>
      <avro:button id="avro-mouse" x="0" y="0" w="16" h="16" normal="0,0,16,16"/>
      <avro:button id="tools" x="0" y="0" w="16" h="16" normal="0,0,16,16"/>
      <avro:button id="web" x="0" y="0" w="16" h="16" normal="0,0,16,16"/>
      <avro:button id="help" x="0" y="0" w="16" h="16" normal="0,0,16,16"/>
      <avro:button id="exit" x="0" y="0" w="16" h="16" normal="0,0,16,16"/>"##;

    /// A 16x16 skin with a backdrop and every control on one cell.
    fn small(art: &str) -> Vec<u8> {
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:avro="urn:avro:skin"
     width="16" height="16" viewBox="0 0 16 16">
  <metadata>
    <avro:skin format="svg" version="1">
      <avro:bar width="16" height="16">
        <avro:background rect="0,0,16,16"/>
      </avro:bar>
      {BUTTONS}
      <avro:mode id="keyboard-mode" x="0" y="0" w="16" h="16"/>
    </avro:skin>
  </metadata>
  {art}
</svg>"##,
        )
        .into_bytes()
    }

    fn load(source: &[u8]) -> VectorSkin {
        VectorSkin::load(source, &Limits::default()).expect("the fixture loads")
    }

    /// The nearest-neighbour doubling of a 1x image: what Slint would show if it
    /// were handed the 1x bitmap and stretched it.
    fn doubled(image: &RgbaImage) -> RgbaImage {
        let mut pixels = Vec::with_capacity((image.width * image.height * 16) as usize);
        for y in 0..image.height {
            let mut row = Vec::new();
            for x in 0..image.width {
                let pixel = image.pixel(x, y).expect("in bounds");
                row.extend_from_slice(&pixel);
                row.extend_from_slice(&pixel);
            }
            for _ in 0..2 {
                pixels.extend_from_slice(&row);
            }
        }
        RgbaImage {
            width: image.width * 2,
            height: image.height * 2,
            pixels,
        }
    }

    #[test]
    fn a_skin_reports_the_geometry_it_declares() {
        let skin = load(&small(
            r##"<rect x="0" y="0" width="16" height="16" fill="#ff0000"/>"##,
        ));
        assert_eq!(skin.bar_size(), (16, 16));
        assert_eq!(skin.canvas(), (16, 16));
        assert_eq!(skin.buttons().len(), 9);
        assert_eq!(
            skin.label_style(),
            &LabelStyle::default(),
            "no label declared"
        );
        assert_eq!(skin.preview(), None);
        let tools = skin.button("tools").expect("tools is declared");
        assert_eq!(tools.draw, Rect::new(0, 0, 16, 16));
        assert_eq!(tools.hit, tools.draw);
        assert_eq!(
            skin.assets()
                .filter(|asset| asset.kind == AssetKind::Background)
                .count(),
            1,
        );
    }

    #[test]
    fn an_asset_renders_at_its_declared_size() {
        let skin = load(&small(
            r##"<rect x="0" y="0" width="16" height="16" fill="#ff0000"/>"##,
        ));
        let image = skin
            .render(&AssetRef::new("tools", State::Normal, None), 1)
            .expect("the picture renders");
        assert_eq!((image.width, image.height), (16, 16));
        assert_eq!(image.pixels.len(), 16 * 16 * 4);
        assert_eq!(
            image.pixel(8, 8),
            Some([255, 0, 0, 255]),
            "an opaque red cell stays an opaque red cell",
        );
    }

    #[test]
    fn scale_two_is_exactly_twice_as_big() {
        let skin = load(&small(
            r##"<rect x="0" y="0" width="16" height="16" fill="#ff0000"/>"##,
        ));
        let one = skin
            .render(&AssetRef::new("tools", State::Normal, None), 1)
            .expect("1x renders");
        let two = skin
            .render(&AssetRef::new("tools", State::Normal, None), 2)
            .expect("2x renders");
        assert_eq!((one.width, one.height), (16, 16));
        assert_eq!(
            (two.width, two.height),
            (one.width * 2, one.height * 2),
            "a 2x pixmap is exactly the asset at scale 2",
        );
        assert_eq!(two.pixels.len(), 32 * 32 * 4);
    }

    #[test]
    fn a_large_canvas_renders_only_the_asset() {
        // The sheet is 4096x4096 and the asset is 30x30: a renderer that painted
        // the sheet would allocate 64 MiB per asset, and this test's pixmap is
        // the proof that it does not.
        let source = String::from(
            r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:avro="urn:avro:skin"
     width="4096" height="4096" viewBox="0 0 4096 4096">
  <metadata>
    <avro:skin format="svg" version="1">
      <avro:bar width="285" height="30">
        <avro:background rect="0,0,285,30"/>
      </avro:bar>
      <avro:button id="avro-icon" x="0" y="0" w="30" h="30" normal="0,0,30,30"/>
      <avro:button id="keyboard-layout" x="30" y="0" w="30" h="30" normal="0,0,30,30"/>
      <avro:button id="layout-viewer" x="60" y="0" w="30" h="30" normal="0,0,30,30"/>
      <avro:button id="avro-mouse" x="90" y="0" w="30" h="30" normal="0,0,30,30"/>
      <avro:button id="tools" x="120" y="0" w="30" h="30" normal="0,0,30,30"/>
      <avro:button id="web" x="150" y="0" w="30" h="30" normal="0,0,30,30"/>
      <avro:button id="help" x="180" y="0" w="30" h="30" normal="0,0,30,30"/>
      <avro:button id="exit" x="210" y="0" w="30" h="30" normal="0,0,30,30"/>
      <avro:mode id="keyboard-mode" x="240" y="0" w="30" h="30"/>
    </avro:skin>
  </metadata>
  <rect x="0" y="0" width="30" height="30" fill="#00ff00"/>
</svg>"##,
        );
        let skin = load(source.as_bytes());
        assert_eq!(skin.canvas(), (4096, 4096));
        let image = skin
            .render(&AssetRef::new("tools", State::Normal, None), 1)
            .expect("the 30x30 asset renders");
        assert_eq!((image.width, image.height), (30, 30));
        assert_eq!(image.pixels.len(), 30 * 30 * 4, "one asset, not one sheet");
    }

    #[test]
    fn scale_two_is_not_a_doubled_scale_one() {
        // The sharpness proof: at 2x the circle is rasterised at 2x and its edge
        // is antialiased against a finer grid, so it differs from the nearest
        // doubling of the 1x pixels. A bitmap that were merely stretched would
        // match the doubling exactly.
        let skin = load(&small(r##"<circle cx="8" cy="8" r="7" fill="#3366cc"/>"##));
        let one = skin
            .render(&AssetRef::new("avro-icon", State::Normal, None), 1)
            .expect("1x renders");
        let two = skin
            .render(&AssetRef::new("avro-icon", State::Normal, None), 2)
            .expect("2x renders");
        let stretched = doubled(&one);
        assert_eq!((two.width, two.height), (stretched.width, stretched.height));
        let differing = (0..two.height)
            .flat_map(|y| (0..two.width).map(move |x| (x, y)))
            .filter(|&(x, y)| two.pixel(x, y) != stretched.pixel(x, y))
            .count();
        assert!(
            differing > 0,
            "a 2x render must not be the 1x bitmap stretched",
        );
    }

    #[test]
    fn the_bytes_are_premultiplied() {
        let skin = load(&small(
            r##"<rect x="0" y="0" width="16" height="16" fill="#ff0000" fill-opacity="0.5"/>"##,
        ));
        let image = skin
            .render(&AssetRef::new("tools", State::Normal, None), 1)
            .expect("renders");
        let [red, green, blue, alpha] = image.pixel(8, 8).expect("in bounds");
        assert_eq!((green, blue), (0, 0), "the colour is pure red");
        assert!(
            (100..=160).contains(&alpha),
            "half opacity is about half alpha, got {alpha}",
        );
        assert!(
            red.abs_diff(alpha) <= 1,
            "premultiplied red equals alpha ({red} vs {alpha}); an \
             un-premultiplied 255 would mean a conversion happened",
        );
    }

    #[test]
    fn an_absent_state_falls_back_to_normal() {
        let skin = load(&small(r##"<circle cx="8" cy="8" r="7" fill="#3366cc"/>"##));
        let normal = skin
            .render(&AssetRef::new("tools", State::Normal, None), 1)
            .expect("normal renders");
        let over = skin
            .render(&AssetRef::new("tools", State::Over, None), 1)
            .expect("over falls back to normal");
        assert_eq!(normal, over, "a skin without `over` draws its `normal`");
    }

    #[test]
    fn the_mode_picture_depends_on_the_label() {
        let source = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:avro="urn:avro:skin"
     width="16" height="8" viewBox="0 0 16 8">
  <metadata>
    <avro:skin format="svg" version="1">
      <avro:bar width="16" height="8"/>
      <avro:button id="avro-icon" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>
      <avro:button id="keyboard-layout" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>
      <avro:button id="layout-viewer" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>
      <avro:button id="avro-mouse" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>
      <avro:button id="tools" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>
      <avro:button id="web" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>
      <avro:button id="help" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>
      <avro:button id="exit" x="0" y="0" w="8" h="8" normal="0,0,8,8"/>
      <avro:mode id="keyboard-mode" x="0" y="0" w="8" h="8">
        <avro:state state="normal" label="English" rect="0,0,8,8"/>
        <avro:state state="normal" label="বাংলা" rect="8,0,8,8"/>
      </avro:mode>
    </avro:skin>
  </metadata>
  <rect x="0" y="0" width="8" height="8" fill="#ff0000"/>
  <rect x="8" y="0" width="8" height="8" fill="#0000ff"/>
</svg>"##;
        let skin = load(source.as_bytes());
        let english = skin
            .render(
                &AssetRef::new("keyboard-mode", State::Normal, Some("English")),
                1,
            )
            .expect("English renders");
        let bangla = skin
            .render(
                &AssetRef::new("keyboard-mode", State::Normal, Some("বাংলা")),
                1,
            )
            .expect("বাংলা renders");
        assert_eq!(english.pixel(4, 4), Some([255, 0, 0, 255]));
        assert_eq!(bangla.pixel(4, 4), Some([0, 0, 255, 255]));
        assert_ne!(english, bangla, "two labels are two pictures");
    }

    #[test]
    fn a_missing_picture_is_an_error_not_a_blank() {
        let skin = load(&small(
            r##"<rect x="0" y="0" width="16" height="16" fill="#ff0000"/>"##,
        ));
        let error = skin
            .render(&AssetRef::new("nope", State::Normal, None), 1)
            .expect_err("no such control");
        assert!(matches!(error, SkinError::MissingAsset(_)), "{error:?}");
    }

    #[test]
    fn the_sheet_wide_pictures_are_reachable_too() {
        let skin = load(&small(
            r##"<rect x="0" y="0" width="16" height="16" fill="#ff0000"/>"##,
        ));
        let background = skin
            .render(&AssetRef::new("background", State::Normal, None), 1)
            .expect("the backdrop renders");
        assert_eq!((background.width, background.height), (16, 16));
        let missing = skin
            .render(&AssetRef::new("preview", State::Normal, None), 1)
            .expect_err("this fixture declares no preview");
        assert!(matches!(missing, SkinError::MissingAsset(_)));
    }

    #[test]
    fn a_scale_of_zero_is_refused() {
        let skin = load(&small(
            r##"<rect x="0" y="0" width="16" height="16" fill="#ff0000"/>"##,
        ));
        let error = skin
            .render(&AssetRef::new("tools", State::Normal, None), 0)
            .expect_err("a zero scale cannot be rendered");
        assert_eq!(error, SkinError::BadScale(0));
    }

    #[test]
    fn at_one_to_one_every_pixel_is_exact() {
        // The anchor for the whole "pixel-perfect" claim. A half-pixel error in
        // the transform softens every edge in every skin and no other test would
        // notice, because antialiasing still produces a plausible picture. Two
        // flat 8x8 halves on a 16x16 sheet: every one of the 256 pixels must be
        // exactly one colour or the other, including the two columns either side
        // of the boundary.
        let skin = load(&small(
            r##"<rect x="0" y="0" width="8" height="16" fill="#ff0000"/>
  <rect x="8" y="0" width="8" height="16" fill="#0000ff"/>"##,
        ));
        let image = skin
            .render(&AssetRef::new("tools", State::Normal, None), 1)
            .expect("the picture renders");
        assert_eq!((image.width, image.height), (16, 16));

        for y in 0..16 {
            for x in 0..16 {
                let expected = if x < 8 {
                    [255, 0, 0, 255]
                } else {
                    [0, 0, 255, 255]
                };
                assert_eq!(
                    image.pixel(x, y),
                    Some(expected),
                    "pixel ({x}, {y}) is not exactly the flat colour it should be",
                );
            }
        }
        // Spelled out, because these are the four pixels a half-pixel shift
        // moves: the last column of the left half and the first of the right.
        assert_eq!(image.pixel(7, 0), Some([255, 0, 0, 255]));
        assert_eq!(image.pixel(7, 15), Some([255, 0, 0, 255]));
        assert_eq!(image.pixel(8, 0), Some([0, 0, 255, 255]));
        assert_eq!(image.pixel(8, 15), Some([0, 0, 255, 255]));
    }

    #[test]
    fn deeply_nested_artwork_is_refused_before_the_renderer_recurses() {
        // `usvg` builds its tree by recursion; two hundred groups is enough to
        // prove the depth limit is enforced, and the fixture is cheap.
        let mut nested = String::from(r##"<g>"##);
        for _ in 1..200 {
            nested.push_str("<g>");
        }
        nested.push_str(r##"<rect x="0" y="0" width="16" height="16" fill="#ff0000"/>"##);
        for _ in 0..200 {
            nested.push_str("</g>");
        }
        let error = VectorSkin::load(&small(&nested), &Limits::default())
            .expect_err("two hundred nested groups are over the limit");
        assert!(
            matches!(
                &error,
                SkinError::NestingTooDeep { element, depth, limit }
                    if element == "g" && *depth > *limit
            ),
            "{error:?}",
        );

        // A document inside the limit still loads.
        let shallow =
            r##"<g><g><rect x="0" y="0" width="16" height="16" fill="#ff0000"/></g></g>"##;
        assert!(VectorSkin::load(&small(shallow), &Limits::default()).is_ok());
    }

    #[test]
    fn a_raster_image_is_refused_whatever_its_reference() {
        // `raster-images` is off, so `usvg` would skip it and log to nobody; the
        // manifest pass is the only thing that can refuse it.
        for href in [
            "data:image/png;base64,iVBORw0KGgo=",
            "file:///C:/Windows/winlogon.exe",
            "art/logo.png",
            "#nested",
        ] {
            let source = small(r##"<rect x="0" y="0" width="16" height="16" fill="#ff0000"/>"##);
            let text = String::from_utf8(source).expect("the fixture is UTF-8");
            let with_image = text.replace(
                "</svg>",
                &format!(r#"<image href="{href}" width="16" height="16"/></svg>"#),
            );
            let error = VectorSkin::load(with_image.as_bytes(), &Limits::default())
                .expect_err("a version 1 skin has no raster content");
            assert_eq!(error, SkinError::RasterNotAllowed, "{href}");
        }
    }

    #[test]
    fn an_asset_over_the_pixel_budget_is_refused_by_size() {
        // A 4096x4096 asset at scale 4 would be 16 384^2 pixels, 604 MiB: the
        // budget is checked before the allocator sees the request.
        let source = String::from(
            r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:avro="urn:avro:skin"
     width="4096" height="4096" viewBox="0 0 4096 4096">
  <metadata>
    <avro:skin format="svg" version="1">
      <avro:bar width="4096" height="4096"/>
      <avro:button id="avro-icon" x="0" y="0" w="4096" h="4096" normal="0,0,4096,4096"/>
      <avro:button id="keyboard-layout" x="0" y="0" w="4096" h="4096" normal="0,0,4096,4096"/>
      <avro:button id="layout-viewer" x="0" y="0" w="4096" h="4096" normal="0,0,4096,4096"/>
      <avro:button id="avro-mouse" x="0" y="0" w="4096" h="4096" normal="0,0,4096,4096"/>
      <avro:button id="tools" x="0" y="0" w="4096" h="4096" normal="0,0,4096,4096"/>
      <avro:button id="web" x="0" y="0" w="4096" h="4096" normal="0,0,4096,4096"/>
      <avro:button id="help" x="0" y="0" w="4096" h="4096" normal="0,0,4096,4096"/>
      <avro:button id="exit" x="0" y="0" w="4096" h="4096" normal="0,0,4096,4096"/>
      <avro:mode id="keyboard-mode" x="0" y="0" w="4096" h="4096"/>
    </avro:skin>
  </metadata>
</svg>"##,
        );
        let skin = load(source.as_bytes());
        let error = skin
            .render(&AssetRef::new("tools", State::Normal, None), 4)
            .expect_err("16384x16384 is over the budget");
        match &error {
            SkinError::BadRect { what, why } => {
                assert_eq!(what, "tools at scale 4");
                assert!(why.contains("16384x16384"), "{why}");
                assert!(why.contains("budget"), "{why}");
            }
            other => panic!("{other:?}"),
        }
        // At scale 1 the same asset is exactly at the 4096^2 budget and renders.
        assert!(
            skin.render(&AssetRef::new("tools", State::Normal, None), 1)
                .is_ok(),
        );
    }
}
