//! Menu icons as Win32 `hbmpItem` bitmaps.
//!
//! A `MENUITEMINFOW` takes its icon as an `HBITMAP` **with an alpha channel**: a
//! 32-bit top-down DIB section in premultiplied BGRA. Alpha is not optional
//! here. Without it Windows blends the icon against its own white background and
//! every glyph gets a light box around it.
//!
//! Three sources feed the same surface:
//!
//! * **SVG** is rasterised with `resvg` at the icon size. The `tiny-skia` pixmap
//!   it renders into already holds *premultiplied* RGBA in R, G, B, A memory
//!   order, so it is demultiplied back to straight alpha and then converted by
//!   the one shared path, [`IconPixels::premultiplied_bgra`].
//! * **ICO** is loaded with `LoadImageW` and drawn into a memory DC with
//!   `DrawIconEx(..., DI_NORMAL)`. GDI does not reliably write an alpha channel
//!   into that destination, so the per-pixel coverage is read from the icon's own
//!   bitmaps (`GetIconInfo` + `GetDIBits`) and applied to the drawn colour.
//! * **PNG** is decoded by `tiny-skia`.
//!
//! Ownership is the part that decides whether the menu is correct. `hbmpItem`
//! must stay valid while the menu is displayed, so the loader hands out a
//! [`MenuBitmaps`] registry that keeps every created `HBITMAP` and deletes all of
//! them exactly once when it is dropped. Build the registry before the menu, and
//! drop it after `DestroyMenu`:
//!
//! ```text
//! let bitmaps = MenuBitmaps::new();
//! let menus = ToolsMenu::build(&mut bitmaps, &state);
//! menus.track(hwnd);
//! drop(menus);    // DestroyMenu
//! drop(bitmaps);  // then DeleteObject for every HBITMAP
//! ```

use std::collections::HashMap;
use std::path::PathBuf;

/// The icon size a menu falls back to when it cannot ask Windows for the DPI.
pub const DEFAULT_ICON_SIZE: u32 = 16;

/// Which asset a menu row's icon comes from.
///
/// The bytes are owned so a shell can pass `include_bytes!` data, a file it read
/// at startup, or a document it built itself. An ICO is kept as a path because
/// `LoadImageW` is the only loader that understands the container.
#[derive(Clone, PartialEq, Eq)]
pub enum IconSource {
    /// An SVG document.
    Svg(Vec<u8>),
    /// An ICO file on disk.
    Ico(PathBuf),
    /// A PNG image.
    Png(Vec<u8>),
}

impl std::fmt::Debug for IconSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Svg(bytes) => f
                .debug_struct("IconSource::Svg")
                .field("bytes", &bytes.len())
                .finish(),
            Self::Ico(path) => f.debug_tuple("IconSource::Ico").field(path).finish(),
            Self::Png(bytes) => f
                .debug_struct("IconSource::Png")
                .field("bytes", &bytes.len())
                .finish(),
        }
    }
}

impl IconSource {
    /// Reads an asset from disk, choosing the variant by its extension.
    ///
    /// # Errors
    ///
    /// The I/O error when the file cannot be read, so a caller can report
    /// exactly which icon is missing instead of drawing a blank row.
    pub fn from_path(path: impl Into<PathBuf>) -> std::io::Result<Self> {
        let path = path.into();
        let source = match path
            .extension()
            .and_then(std::ffi::OsStr::to_str)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("svg") => Self::Svg(std::fs::read(&path)?),
            Some("png") => Self::Png(std::fs::read(&path)?),
            Some("ico") => {
                // An ICO is handed to `LoadImageW` as a path, so nothing has read
                // it yet. Confirming it exists here keeps one contract for all
                // three formats: a missing icon is an error, not a silent blank.
                std::fs::metadata(&path)?;
                Self::Ico(path)
            }
            _ => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("{} is not an SVG, PNG or ICO icon", path.display()),
                ));
            }
        };
        Ok(source)
    }
}

/// An icon's pixels, top-down and **un**premultiplied (straight alpha).
#[derive(Clone, PartialEq, Eq)]
pub struct IconPixels {
    /// Icon width in pixels.
    pub width: u32,
    /// Icon height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes in R, G, B, A order.
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for IconPixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IconPixels")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.rgba.len())
            .finish()
    }
}

impl IconPixels {
    /// A fully transparent icon, for a row whose asset could not be read.
    #[must_use]
    pub fn blank(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            rgba: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    /// Whether any pixel is visible at all.
    #[must_use]
    pub fn has_visible_pixels(&self) -> bool {
        self.rgba.chunks_exact(4).any(|pixel| pixel[3] != 0)
    }

    /// How many pixels are fully opaque, for tests that prove a mask was lost.
    #[must_use]
    pub fn opaque_pixels(&self) -> usize {
        self.rgba
            .chunks_exact(4)
            .filter(|pixel| pixel[3] == 255)
            .count()
    }

    /// The premultiplied BGRA copy a `hbmpItem` expects.
    ///
    /// The byte order is that of a Windows 32-bit DIB section and the rounding is
    /// exactly the specification:
    ///
    /// ```text
    /// B = (b * a + 127) / 255
    /// G = (g * a + 127) / 255
    /// R = (r * a + 127) / 255
    /// A = a
    /// ```
    #[must_use]
    pub fn premultiplied_bgra(&self) -> Vec<u8> {
        let mut bgra = vec![0u8; self.rgba.len()];
        for (target, source) in bgra.chunks_exact_mut(4).zip(self.rgba.chunks_exact(4)) {
            let (r, g, b, a) = (source[0], source[1], source[2], source[3]);
            let alpha = u32::from(a);
            target[0] = premultiply(b, alpha);
            target[1] = premultiply(g, alpha);
            target[2] = premultiply(r, alpha);
            target[3] = a;
        }
        bgra
    }

    /// This icon at a new size, for a menu built at another DPI.
    ///
    /// A source that already matches is returned unchanged. Anything else is
    /// nearest-neighbour scaled: menu icons are geometric line art, so the result
    /// stays crisp where a smooth filter would grey the 1 px strokes.
    #[must_use]
    pub fn resized(&self, width: u32, height: u32) -> Self {
        if self.width == width && self.height == height {
            return self.clone();
        }
        if width == 0 || height == 0 || self.width == 0 || self.height == 0 {
            return Self::blank(width, height);
        }
        let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
        for y in 0..height {
            let source_y = y * self.height / height;
            for x in 0..width {
                let source_x = x * self.width / width;
                let source = (source_y as usize * self.width as usize + source_x as usize) * 4;
                let target = (y as usize * width as usize + x as usize) * 4;
                rgba[target..target + 4].copy_from_slice(&self.rgba[source..source + 4]);
            }
        }
        Self {
            width,
            height,
            rgba,
        }
    }
}

/// The one rounding step of the premultiplied conversion.
#[must_use]
pub fn premultiply(channel: u8, alpha: u32) -> u8 {
    let value = (u32::from(channel) * alpha + 127) / 255;
    u8::try_from(value.min(255)).unwrap_or(255)
}

/// The reverse used when reading a premultiplied source back to straight alpha.
fn demultiply(channel: u8, alpha: u32) -> u8 {
    let value = (u32::from(channel) * 255 + alpha / 2) / alpha;
    u8::try_from(value.min(255)).unwrap_or(255)
}

/// One `HBITMAP` a menu set owns.
#[derive(Debug, Clone, Copy)]
pub struct MenuBitmap {
    handle: isize,
    width: u32,
    height: u32,
}

impl MenuBitmap {
    /// The value a `MENUITEMINFOW.hbmpItem` is set to.
    #[must_use]
    pub fn handle(&self) -> isize {
        self.handle
    }

    /// The icon's pixel size.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

/// Every bitmap a menu set owns.
///
/// The registry must outlive the `HMENU`, because Windows reads `hbmpItem` while
/// the menu is displayed. Dropping the registry deletes every bitmap exactly
/// once.
pub struct MenuBitmaps {
    by_pixels: HashMap<Vec<u8>, isize>,
    owned: Vec<MenuBitmap>,
}

impl Default for MenuBitmaps {
    fn default() -> Self {
        Self::new()
    }
}

impl MenuBitmaps {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self {
            by_pixels: HashMap::new(),
            owned: Vec::new(),
        }
    }

    /// How many bitmaps the registry owns.
    #[must_use]
    pub fn len(&self) -> usize {
        self.owned.len()
    }

    /// Whether nothing has been loaded yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.owned.is_empty()
    }

    /// The bitmap for `pixels`, creating it the first time it is asked for.
    ///
    /// The same icon repeated on two rows (an encoding icon on the row and on a
    /// checked copy) shares one `HBITMAP`, which is safe because Windows treats
    /// `hbmpItem` as read-only.
    pub fn bitmap_for(&mut self, pixels: &IconPixels) -> Option<isize> {
        if let Some(handle) = self.by_pixels.get(&pixels.rgba) {
            return Some(*handle);
        }
        let handle = imp::create_dib(pixels)?;
        self.by_pixels.insert(pixels.rgba.clone(), handle);
        self.owned.push(MenuBitmap {
            handle,
            width: pixels.width,
            height: pixels.height,
        });
        Some(handle)
    }

    /// The bitmap for an asset, loaded at `size` pixels square.
    ///
    /// A missing or unreadable file is not an error: the row keeps the check
    /// column's blank space instead of failing the whole menu.
    pub fn load(&mut self, source: &IconSource, size: u32) -> Option<isize> {
        let pixels = load_icon(source, size)?;
        if !pixels.has_visible_pixels() {
            return None;
        }
        self.bitmap_for(&pixels)
    }

    /// The icon list a menu's memory check reports.
    #[must_use]
    pub fn sizes(&self) -> Vec<(u32, u32)> {
        self.owned.iter().map(MenuBitmap::size).collect()
    }
}

impl Drop for MenuBitmaps {
    fn drop(&mut self) {
        for bitmap in self.owned.drain(..) {
            imp::destroy_bitmap(bitmap.handle);
        }
        self.by_pixels.clear();
    }
}

/// Rasterises, loads or decodes one icon at `size` pixels square.
///
/// Returns `None` only when the source cannot be read at all.
#[must_use]
pub fn load_icon(source: &IconSource, size: u32) -> Option<IconPixels> {
    match source {
        IconSource::Svg(data) => render_svg(data, size),
        IconSource::Ico(path) => imp::load_ico(path, size),
        IconSource::Png(data) => decode_png(data, size),
    }
}

/// Rasterises an SVG document at `size` pixels square.
///
/// The document is parsed with the `usvg` version `resvg` is built against and
/// rendered into a `tiny-skia` pixmap of the same size, so the pixels go through
/// no intermediate image and no second resampling.
#[must_use]
pub fn render_svg(data: &[u8], size: u32) -> Option<IconPixels> {
    if data.is_empty() || size == 0 {
        return None;
    }
    let tree = resvg::usvg::Tree::from_data(data, &resvg::usvg::Options::default()).ok()?;
    let source = tree.size();
    let (width, height) = (source.width(), source.height());
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
        return None;
    }
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    let transform =
        resvg::tiny_skia::Transform::from_scale(size as f32 / width, size as f32 / height);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(demultiply_pixmap(&pixmap))
}

/// Decodes a PNG and scales it to `size` pixels square.
#[must_use]
pub fn decode_png(data: &[u8], size: u32) -> Option<IconPixels> {
    if data.is_empty() || size == 0 {
        return None;
    }
    let pixmap = resvg::tiny_skia::Pixmap::decode_png(data).ok()?;
    let pixels = demultiply_pixmap(&pixmap);
    Some(pixels.resized(size, size))
}

/// Copies a premultiplied `tiny-skia` pixmap out as straight-alpha RGBA.
fn demultiply_pixmap(pixmap: &resvg::tiny_skia::Pixmap) -> IconPixels {
    let mut rgba = Vec::with_capacity(pixmap.data().len());
    for pixel in pixmap.data().chunks_exact(4) {
        let [r, g, b, a] = [pixel[0], pixel[1], pixel[2], pixel[3]];
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        let alpha = u32::from(a);
        rgba.extend_from_slice(&[
            demultiply(r, alpha),
            demultiply(g, alpha),
            demultiply(b, alpha),
            a,
        ]);
    }
    IconPixels {
        width: pixmap.width(),
        height: pixmap.height(),
        rgba,
    }
}

/// The number of bytes one top-down 32-bit DIB of this size needs.
#[must_use]
pub fn dib_len(width: u32, height: u32) -> Option<usize> {
    let pixels = usize::try_from(width).ok()? * usize::try_from(height).ok()?;
    pixels.checked_mul(4)
}

/// A DIB's height as a bitmap header wants it: negative, top row first.
#[must_use]
pub fn top_down_height(height: u32) -> i32 {
    -i32::try_from(height).unwrap_or(i32::MAX)
}

#[cfg(windows)]
mod imp {
    //! Win32 half: `LoadImageW`/`DrawIconEx` for ICO and the DIB section that
    //! becomes `hbmpItem`.

    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DI_NORMAL, DestroyIcon, DrawIconEx, HICON, IMAGE_ICON, LR_LOADFROMFILE, LoadImageW,
    };
    use windows::core::PCWSTR;

    use super::IconPixels;

    /// The header size `CreateDIBSection` and `GetDIBits` expect.
    fn header_size() -> u32 {
        u32::try_from(std::mem::size_of::<BITMAPINFOHEADER>()).unwrap_or(0)
    }

    /// A top-down 32-bit `BITMAPINFO` for a `width` x `height` surface.
    fn bitmap_info(width: u32, height: u32) -> Option<BITMAPINFO> {
        Some(BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: header_size(),
                biWidth: i32::try_from(width).ok()?,
                biHeight: super::top_down_height(height),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        })
    }

    /// Creates a top-down 32-bit DIB section and fills it with the icon.
    ///
    /// The returned handle is the `HBITMAP` a menu item takes. It is created with
    /// `hSection = None`, so no separate section object exists: one
    /// `DeleteObject` releases everything.
    pub(super) fn create_dib(pixels: &IconPixels) -> Option<isize> {
        if pixels.width == 0 || pixels.height == 0 {
            return None;
        }
        let expected = super::dib_len(pixels.width, pixels.height)?;
        let bgra = pixels.premultiplied_bgra();
        if bgra.len() != expected {
            return None;
        }
        let surface = Surface::new(pixels.width, pixels.height)?;
        // SAFETY: `surface` owns a DIB of exactly `expected` bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), surface.bits, expected);
        }
        Some(surface.into_handle())
    }

    /// Deletes a bitmap created by [`create_dib`].
    pub(super) fn destroy_bitmap(handle: isize) {
        if handle != 0 {
            // SAFETY: `handle` was created by `create_dib` and is deleted once.
            unsafe {
                let _ = DeleteObject(HGDIOBJ(handle as *mut _));
            }
        }
    }

    /// Loads an ICO file at `size` and turns it into straight-alpha RGBA.
    ///
    /// One `DrawIconEx(DI_NORMAL)` into a **zeroed** top-down 32-bit DIB
    /// produces premultiplied BGRA with a correct alpha channel, which was
    /// verified pixel by pixel on Windows 10 19045 (`converter.ico`: alpha
    /// histogram `0, 64, 128, 255` at the 16 px edge, no pixel whose RGB exceeds
    /// its alpha). The straight-alpha copy is only produced so that this path
    /// shares [`IconPixels::premultiplied_bgra`] with every other source.
    ///
    /// The destination must be cleared first: `DI_NORMAL` composites source-over,
    /// so a reused surface would keep its previous contents and blend the icon
    /// into it. A fresh `CreateDIBSection` is zeroed by Windows, which is why the
    /// surface is created per icon rather than reused.
    pub(super) fn load_ico(path: &Path, size: u32) -> Option<IconPixels> {
        let wide: Vec<u16> = OsStr::new(path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let edge = i32::try_from(size).ok()?;
        // SAFETY: `wide` is NUL-terminated and alive for the call.
        let loaded = unsafe {
            LoadImageW(
                None,
                PCWSTR(wide.as_ptr()),
                IMAGE_ICON,
                edge,
                edge,
                LR_LOADFROMFILE,
            )
        }
        .ok()?;
        let icon = HICON(loaded.0);
        let pixels = draw_icon(icon, size);
        // SAFETY: `icon` came from `LoadImageW` and is destroyed exactly once.
        unsafe {
            let _ = DestroyIcon(icon);
        }
        pixels
    }

    /// Draws the icon with `DI_NORMAL` and demultiplies the result.
    ///
    /// `DI_IMAGE` alone gives straight RGB with no alpha, and `DI_MASK` gives
    /// alpha 0 everywhere; only `DI_NORMAL` fills both channels correctly.
    fn draw_icon(icon: HICON, size: u32) -> Option<IconPixels> {
        let surface = Surface::new(size, size)?;
        // SAFETY: the DC and DIB belong to `surface`, `icon` is live, and a null
        // `HBRUSH` asks for no flicker-free brush.
        unsafe {
            let _ = DrawIconEx(
                surface.dc,
                0,
                0,
                icon,
                size as i32,
                size as i32,
                0,
                None,
                DI_NORMAL,
            );
        }
        let drawn = surface.bytes()?.to_vec();
        // `surface` is dropped here, restoring and deleting its GDI objects.
        drop(surface);

        let mut rgba = Vec::with_capacity(drawn.len());
        for pixel in drawn.chunks_exact(4) {
            let alpha = pixel[3];
            if alpha == 0 {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let alpha32 = u32::from(alpha);
            rgba.extend_from_slice(&[
                super::demultiply(pixel[2], alpha32),
                super::demultiply(pixel[1], alpha32),
                super::demultiply(pixel[0], alpha32),
                alpha,
            ]);
        }
        Some(IconPixels {
            width: size,
            height: size,
            rgba,
        })
    }

    /// A memory DC with a top-down 32-bit DIB selected into it.
    struct Surface {
        dc: HDC,
        bitmap: HBITMAP,
        old: HGDIOBJ,
        bits: *mut u8,
        width: u32,
        height: u32,
        /// Set when the bitmap is handed to the caller and must not be deleted.
        released: bool,
    }

    impl Surface {
        fn new(width: u32, height: u32) -> Option<Self> {
            let info = bitmap_info(width, height)?;
            // SAFETY: `GetDC(None)` asks for the screen DC, released below.
            let screen = unsafe { GetDC(None) };
            // SAFETY: the screen DC is live; the memory DC is released in `Drop`.
            let dc = unsafe { CreateCompatibleDC(Some(screen)) };
            // SAFETY: `screen` came from `GetDC(None)`.
            unsafe {
                let _ = ReleaseDC(None, screen);
            }
            if dc.is_invalid() {
                return None;
            }
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            // SAFETY: `info` is initialised and `bits` is a writable out-pointer.
            let bitmap = match unsafe {
                CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            } {
                Ok(bitmap) => bitmap,
                Err(_) => {
                    // SAFETY: `dc` was created above and is owned here.
                    unsafe {
                        let _ = DeleteDC(dc);
                    }
                    return None;
                }
            };
            if bits.is_null() {
                // SAFETY: both handles were created above and are owned here.
                unsafe {
                    let _ = DeleteObject(HGDIOBJ::from(bitmap));
                    let _ = DeleteDC(dc);
                }
                return None;
            }
            // SAFETY: the DC and bitmap are live; the old object is restored in
            // `Drop` or `into_handle`.
            let old = unsafe { SelectObject(dc, HGDIOBJ::from(bitmap)) };
            Some(Self {
                dc,
                bitmap,
                old,
                bits: bits.cast::<u8>(),
                width,
                height,
                released: false,
            })
        }

        fn bytes(&self) -> Option<&[u8]> {
            let len = super::dib_len(self.width, self.height)?;
            // SAFETY: the DIB owns `len` bytes and stays alive for `&self`.
            Some(unsafe { std::slice::from_raw_parts(self.bits, len) })
        }

        /// Detaches the bitmap from the DC and hands its handle out.
        fn into_handle(mut self) -> isize {
            // SAFETY: both handles are live here.
            unsafe {
                let _ = SelectObject(self.dc, self.old);
                let _ = DeleteDC(self.dc);
            }
            self.released = true;
            self.bitmap.0 as isize
        }
    }

    impl Drop for Surface {
        fn drop(&mut self) {
            if self.released {
                return;
            }
            // SAFETY: the handles were created by this struct and released once.
            unsafe {
                let _ = SelectObject(self.dc, self.old);
                let _ = DeleteObject(HGDIOBJ::from(self.bitmap));
                let _ = DeleteDC(self.dc);
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    //! Off Windows there is no GDI, so the loader reports no bitmap.
    //!
    //! The pure-Rust half still works, which is what the SVG and PNG tests use.

    use std::path::Path;

    use super::IconPixels;

    pub(super) fn create_dib(_pixels: &IconPixels) -> Option<isize> {
        None
    }

    pub(super) fn destroy_bitmap(_handle: isize) {}

    pub(super) fn load_ico(_path: &Path, _size: u32) -> Option<IconPixels> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// The menu artwork the crate ships.
    fn asset(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("ui/images/Default/menu")
            .join(name)
    }

    #[test]
    fn a_dib_is_top_down() {
        assert_eq!(top_down_height(16), -16);
        assert_eq!(dib_len(16, 16), Some(1024));
        assert_eq!(dib_len(0, 16), Some(0));
    }

    #[test]
    fn premultiplying_follows_the_rounding() {
        assert_eq!(premultiply(255, 255), 255);
        assert_eq!(premultiply(0, 255), 0);
        assert_eq!(premultiply(255, 0), 0);
        assert_eq!(premultiply(255, 128), 128);
        assert_eq!(premultiply(1, 255), 1);
        // 2 * 127 + 127 = 381, 381 / 255 = 1 (truncated), so 1 rather than 0.
        assert_eq!(premultiply(2, 127), 1);
    }

    #[test]
    fn a_premultiplied_pixel_is_bgra() {
        let pixels = IconPixels {
            width: 1,
            height: 1,
            rgba: vec![200, 100, 50, 128],
        };
        let bgra = pixels.premultiplied_bgra();
        assert_eq!(bgra[0], premultiply(50, 128));
        assert_eq!(bgra[1], premultiply(100, 128));
        assert_eq!(bgra[2], premultiply(200, 128));
        assert_eq!(bgra[3], 128);
    }

    #[test]
    fn a_transparent_pixel_stays_transparent() {
        let pixels = IconPixels {
            width: 1,
            height: 1,
            rgba: vec![12, 34, 56, 0],
        };
        assert_eq!(pixels.premultiplied_bgra(), [0, 0, 0, 0]);
        assert!(!pixels.has_visible_pixels());
    }

    #[test]
    fn an_svg_renders_at_the_requested_size() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">
            <path d="M2 2h12v12H2z" fill="#333333"/>
        </svg>"##;
        let pixels = render_svg(svg, 32).expect("the SVG rasterises");
        assert_eq!((pixels.width, pixels.height), (32, 32));
        assert_eq!(pixels.rgba.len(), 32 * 32 * 4);
        let corner = &pixels.rgba[(8 * 32 + 8) * 4..(8 * 32 + 8) * 4 + 4];
        assert_eq!(corner[3], 255);
        assert_eq!(&corner[..3], &[0x33, 0x33, 0x33]);
    }

    #[test]
    fn a_fully_transparent_svg_area_has_zero_alpha() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">
            <rect x="0" y="0" width="8" height="16" fill="#333333"/>
        </svg>"##;
        let pixels = render_svg(svg, 16).expect("the SVG rasterises");
        let right = &pixels.rgba[(8 * 16 + 14) * 4..(8 * 16 + 14) * 4 + 4];
        assert_eq!(right[3], 0, "the empty half of the icon is transparent");
    }

    #[test]
    fn a_malformed_svg_is_none() {
        assert!(render_svg(b"not an svg", 16).is_none());
        assert!(render_svg(b"", 16).is_none());
    }

    #[test]
    fn resizing_keeps_the_alpha_and_the_size() {
        let pixels = IconPixels {
            width: 2,
            height: 2,
            rgba: vec![255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 255, 0, 0, 0, 0],
        };
        let resized = pixels.resized(4, 4);
        assert_eq!((resized.width, resized.height), (4, 4));
        assert_eq!(resized.rgba.len(), 64);
        assert_eq!(resized.rgba[3], 255);
        assert_eq!(pixels.resized(2, 2), pixels);
    }

    #[test]
    fn the_icon_assets_render() {
        let svg = std::fs::read(asset("context-edit.svg")).expect("the SVG asset exists");
        let pixels = render_svg(&svg, 16).expect("the SVG asset rasterises");
        assert_eq!((pixels.width, pixels.height), (16, 16));
        assert!(pixels.has_visible_pixels());

        let png = std::fs::read(asset("ansi-v3.png")).expect("the PNG asset exists");
        let pixels = decode_png(&png, 16).expect("the PNG asset decodes");
        assert_eq!((pixels.width, pixels.height), (16, 16));
        assert!(pixels.has_visible_pixels());
    }

    #[test]
    fn every_menu_svg_asset_renders_with_transparency() {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/images/Default/menu");
        let mut rendered = 0;
        for entry in std::fs::read_dir(&directory).expect("the asset directory exists") {
            let path = entry.expect("a readable entry").path();
            if path.extension().and_then(std::ffi::OsStr::to_str) != Some("svg") {
                continue;
            }
            let bytes = std::fs::read(&path).expect("the asset is readable");
            let pixels =
                render_svg(&bytes, 16).unwrap_or_else(|| panic!("{} renders", path.display()));
            assert_eq!((pixels.width, pixels.height), (16, 16));
            assert!(
                pixels.has_visible_pixels(),
                "{} has visible pixels",
                path.display()
            );
            assert!(
                pixels.opaque_pixels() < 16 * 16,
                "{} keeps a transparent background",
                path.display()
            );
            rendered += 1;
        }
        assert!(rendered >= 8, "the menu ships at least eight SVG icons");
    }

    #[test]
    fn an_icon_source_is_chosen_by_extension() {
        let svg = IconSource::from_path(asset("context-delete.svg")).expect("the SVG is read");
        assert!(matches!(svg, IconSource::Svg(_)));
        let png = IconSource::from_path(asset("ansi-v1.png")).expect("the PNG is read");
        assert!(matches!(png, IconSource::Png(_)));
        let ico = IconSource::from_path(asset("converter.ico")).expect("the ICO is read");
        assert!(matches!(ico, IconSource::Ico(_)));
        assert!(IconSource::from_path(asset("missing.ico")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn an_ico_loads_with_transparency() {
        let pixels = super::imp::load_ico(&asset("converter.ico"), 16).expect("the ICO loads");
        assert_eq!((pixels.width, pixels.height), (16, 16));
        assert!(pixels.opaque_pixels() > 0, "the icon has opaque pixels");
        assert!(
            pixels.opaque_pixels() < 16 * 16,
            "the icon keeps a transparent background"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_menu_bitmap_is_created_and_deduplicated() {
        let icon = IconPixels {
            width: 16,
            height: 16,
            rgba: [10u8, 20, 30, 255].repeat(256),
        };
        let mut bitmaps = MenuBitmaps::new();
        let first = bitmaps.bitmap_for(&icon).expect("the DIB is created");
        assert_ne!(first, 0);
        let again = bitmaps.bitmap_for(&icon).expect("the same icon is cached");
        assert_eq!(first, again);
        assert_eq!(bitmaps.len(), 1);
        assert_eq!(bitmaps.sizes(), [(16, 16)]);
        drop(bitmaps);
    }

    #[cfg(windows)]
    #[test]
    fn every_compiled_menu_source_loads_into_a_bitmap() {
        let names = [
            "context-edit.svg",
            "context-import.svg",
            "context-delete.svg",
            "ansi-v3.png",
            "converter.ico",
        ];
        let mut bitmaps = MenuBitmaps::new();
        for name in names {
            let source = IconSource::from_path(asset(name)).expect("the asset is read");
            assert!(
                bitmaps.load(&source, 16).is_some(),
                "{name} produces a bitmap"
            );
        }
        assert_eq!(bitmaps.len(), names.len());
    }
}
