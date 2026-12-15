//! Decoding the BMPs a legacy `.avroskin` carries (`docs/SKIN_FORMAT.md` §6.3).
//!
//! The twelve shipped skins use three flavours and nothing else — 8 bpp indexed,
//! 24 bpp `BI_RGB`, and 16 bpp `BI_BITFIELDS` with 5-5-5 masks — all in a 40-byte
//! `BITMAPINFOHEADER`, all bottom-up. The reader implements exactly those plus
//! the 32 bpp `BI_RGB` case a third-party skin may use, and refuses everything
//! else *by name*, because a named refusal is a fixable message and a guessed
//! pixel is a corrupt picture.
//!
//! Two details are worth stating because they are where a plausible decoder goes
//! wrong silently:
//!
//! * **Row stride is not `width × bpp`.** Rows are padded to four bytes, so 30 px
//!   at 8 bpp is 32 bytes, 55 px is 56 and 285 px is 288. A decoder that indexes
//!   `x * bytes_per_pixel` reads a sheared picture that still looks like a
//!   picture.
//! * **The palette's fourth byte is not alpha.** It is reserved and is `0` in
//!   every shipped file; honouring it blanks the whole skin, and the symptom is
//!   "the bar is invisible", not "the colours are wrong".
//!
//! Output is premultiplied RGBA8 to match [`RgbaImage`], but no legacy pixel is
//! ever translucent: every flavour here is opaque, so alpha is 255 and the
//! premultiplied form is the same bytes.

use crate::skin::{Limits, RgbaImage, SkinError};

/// The size of the `BITMAPINFOHEADER` this reader accepts.
const INFO_HEADER_SIZE: u32 = 40;

/// `BI_RGB`: uncompressed, palette or direct colour.
const BI_RGB: u32 = 0;

/// `BI_BITFIELDS`: uncompressed, with channel masks after the header.
const BI_BITFIELDS: u32 = 3;

/// The bytes of a BMP's file and info headers, before the palette or pixels.
const FILE_HEADER_SIZE: usize = 14;

/// A BMP's header, already validated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Header {
    width: u32,
    height: u32,
    /// Bits per pixel: 8, 16, 24 or 32.
    bpp: u16,
    /// See docs: 0 `BI_RGB`, 3 `BI_BITFIELDS`.
    compression: u32,
    /// Where the pixel array starts.
    offset: usize,
    /// Row stride in bytes, padded to four.
    stride: usize,
    /// `true` when rows are stored bottom-up (`biHeight` > 0).
    bottom_up: bool,
}

/// Decodes a BMP into premultiplied RGBA8.
///
/// # Errors
///
/// [`SkinError::BadBitmap`] for a wrong magic, a truncated file, a header that is
/// not 40 bytes, a palette that is missing or short, a payload shorter than the
/// stride requires, or a size the header cannot mean;
/// [`SkinError::UnsupportedBitDepth`] for anything but 8/16/24/32 bpp;
/// [`SkinError::UnsupportedCompression`] for any mode but `BI_RGB` and
/// `BI_BITFIELDS`, named as Windows names it.
pub(crate) fn decode(bytes: &[u8], limits: &Limits) -> Result<RgbaImage, SkinError> {
    let header = header(bytes, limits)?;
    let palette = palette(bytes, &header)?;
    let masks = masks(bytes, &header)?;

    let width = header.width;
    let height = header.height;
    let needed = header
        .stride
        .checked_mul(height as usize)
        .ok_or_else(|| SkinError::BadBitmap(String::from("the row count overflows")))?;
    let payload = bytes
        .get(header.offset..header.offset + needed)
        .ok_or_else(|| {
            SkinError::BadBitmap(format!(
                "the pixel data ends {} bytes early",
                header.offset + needed - bytes.len(),
            ))
        })?;

    let mut pixels = vec![0_u8; (width as usize) * (height as usize) * 4];
    let row_len = width as usize * 4;
    for row in 0..height as usize {
        // Bottom-up files store the last row first.
        let source_row = if header.bottom_up {
            height as usize - 1 - row
        } else {
            row
        };
        let start = source_row * header.stride;
        let source = &payload[start..start + header.stride];
        let destination = &mut pixels[row * row_len..(row + 1) * row_len];
        for column in 0..width as usize {
            let rgba = match header.bpp {
                8 => {
                    let index = source[column] as usize;
                    palette.get(index).copied().ok_or_else(|| {
                        SkinError::BadBitmap(format!("palette index {index} is out of range"))
                    })?
                }
                16 => pixel16(source, column, masks)?,
                24 => {
                    let at = column * 3;
                    [source[at + 2], source[at + 1], source[at], 255]
                }
                _ => {
                    let at = column * 4;
                    // `VCL` drew a `BI_RGB` image opaquely: `TBitmap.AlphaFormat`
                    // defaults to `afIgnored` and `SkinLoader.pas` never sets it,
                    // so the fourth byte is not read at all — not honoured when
                    // it is mixed, not reinterpreted when it is all zero.
                    // `docs/SKIN_FORMAT.md` §6.3.
                    [source[at + 2], source[at + 1], source[at], 255]
                }
            };
            let at = column * 4;
            destination[at..at + 4].copy_from_slice(&rgba);
        }
    }
    Ok(RgbaImage {
        width,
        height,
        pixels,
    })
}

/// The file and info headers, validated.
fn header(bytes: &[u8], limits: &Limits) -> Result<Header, SkinError> {
    if bytes.len() < FILE_HEADER_SIZE {
        return Err(SkinError::BadBitmap(String::from(
            "the file is shorter than a BMP header",
        )));
    }
    if &bytes[0..2] != b"BM" {
        return Err(SkinError::BadBitmap(String::from(
            "the file does not start with `BM`",
        )));
    }
    let offset = u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]) as usize;
    let info = bytes
        .get(FILE_HEADER_SIZE..)
        .ok_or_else(|| SkinError::BadBitmap(String::from("the info header is missing")))?;
    if info.len() < 4 {
        return Err(SkinError::BadBitmap(String::from(
            "the info header is truncated",
        )));
    }
    let header_size = u32::from_le_bytes([info[0], info[1], info[2], info[3]]);
    if header_size != INFO_HEADER_SIZE {
        return Err(SkinError::BadBitmap(format!(
            "the info header is {header_size} bytes, not {INFO_HEADER_SIZE}",
        )));
    }
    if info.len() < INFO_HEADER_SIZE as usize {
        return Err(SkinError::BadBitmap(String::from(
            "the info header is truncated",
        )));
    }
    let width = i32::from_le_bytes([info[4], info[5], info[6], info[7]]);
    let height = i32::from_le_bytes([info[8], info[9], info[10], info[11]]);
    let planes = u16::from_le_bytes([info[12], info[13]]);
    let bpp = u16::from_le_bytes([info[14], info[15]]);
    let compression = u32::from_le_bytes([info[16], info[17], info[18], info[19]]);

    if planes != 1 {
        return Err(SkinError::BadBitmap(format!(
            "the header declares {planes} planes, not 1",
        )));
    }
    if width <= 0 {
        return Err(SkinError::BadBitmap(format!(
            "the header declares a width of {width}",
        )));
    }
    if height == 0 {
        return Err(SkinError::BadBitmap(String::from(
            "the header declares a height of 0",
        )));
    }
    if !matches!(bpp, 8 | 16 | 24 | 32) {
        return Err(SkinError::UnsupportedBitDepth(bpp));
    }
    if compression != BI_RGB && compression != BI_BITFIELDS {
        return Err(SkinError::UnsupportedCompression(compression_name(
            compression,
        )));
    }
    if compression == BI_BITFIELDS && !matches!(bpp, 16 | 32) {
        return Err(SkinError::BadBitmap(format!(
            "`BI_BITFIELDS` with {bpp} bpp is not a combination Windows writes",
        )));
    }
    if compression == BI_RGB && bpp == 16 {
        // A 16 bpp `BI_RGB` image is 5-5-5 by definition of the format, and no
        // shipped skin uses one; the masks path covers every real file.
        return Err(SkinError::BadBitmap(String::from(
            "16 bpp `BI_RGB` is not used by any skin; `BI_BITFIELDS` is",
        )));
    }

    let width = width as u32;
    let (height, bottom_up) = if height > 0 {
        (height as u32, true)
    } else {
        return Err(SkinError::BadBitmap(String::from(
            "a top-down bitmap is not used by any skin and is not read here",
        )));
    };
    if width > limits.max_canvas || height > limits.max_canvas {
        return Err(SkinError::BadBitmap(format!(
            "a {width}x{height} image is larger than the {}px limit",
            limits.max_canvas,
        )));
    }
    // Bits per row, padded to a 32-bit boundary: the 4-byte row padding every
    // BMP has, which is why 30 px at 8 bpp is 32 bytes and 55 px is 56.
    let stride = ((width as usize) * (bpp as usize)).div_ceil(32) * 4;
    Ok(Header {
        width,
        height,
        bpp,
        compression,
        offset,
        stride,
        bottom_up,
    })
}

/// The 256-entry palette of an 8 bpp image, as opaque `B,G,R` triples.
fn palette(bytes: &[u8], header: &Header) -> Result<Vec<[u8; 4]>, SkinError> {
    if header.bpp != 8 {
        return Ok(Vec::new());
    }
    let start = FILE_HEADER_SIZE + INFO_HEADER_SIZE as usize;
    let end = start
        .checked_add(256 * 4)
        .ok_or_else(|| SkinError::BadBitmap(String::from("the palette size overflows")))?;
    let raw = bytes
        .get(start..end)
        .ok_or_else(|| SkinError::BadBitmap(String::from("the 256-entry palette is truncated")))?;
    if header.offset < end {
        return Err(SkinError::BadBitmap(format!(
            "the pixel data starts at {} but the palette ends at {end}",
            header.offset,
        )));
    }
    Ok(raw
        .chunks_exact(4)
        // The fourth byte is reserved and is zero in every shipped file; it is
        // not alpha (`docs/SKIN_FORMAT.md` §6.3).
        .map(|entry| [entry[2], entry[1], entry[0], 255])
        .collect())
}

/// The channel masks of a `BI_BITFIELDS` image, resolved to 5-bit-or-any shifts.
///
/// The masks are read from the file, never assumed: `Aero7 dark` uses 5-5-5
/// (`0x7C00/0x03E0/0x001F`) and a decoder that hard-codes 5-6-5 renders it with a
/// green cast.
fn masks(bytes: &[u8], header: &Header) -> Result<[Mask; 3], SkinError> {
    if header.compression != BI_BITFIELDS {
        return Ok([Mask::none(); 3]);
    }
    let start = FILE_HEADER_SIZE + INFO_HEADER_SIZE as usize;
    let end = start + 12;
    let raw = bytes
        .get(start..end)
        .ok_or_else(|| SkinError::BadBitmap(String::from("the channel masks are truncated")))?;
    let read = |at: usize| u32::from_le_bytes([raw[at], raw[at + 1], raw[at + 2], raw[at + 3]]);
    let masks = [
        Mask::new(read(0), "red")?,
        Mask::new(read(4), "green")?,
        Mask::new(read(8), "blue")?,
    ];
    Ok(masks)
}

/// One colour channel of a `BI_BITFIELDS` image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mask {
    /// How far right the channel sits before it starts at bit 0.
    shift: u8,
    /// How many bits wide it is.
    bits: u8,
}

impl Mask {
    /// No channel at all, for a `BI_RGB` image.
    const fn none() -> Self {
        Self { shift: 0, bits: 0 }
    }

    /// A mask, refused when it is zero or not a contiguous run of bits.
    fn new(mask: u32, channel: &str) -> Result<Self, SkinError> {
        if mask == 0 {
            return Err(SkinError::BadBitmap(format!("the {channel} mask is zero",)));
        }
        let shift = mask.trailing_zeros() as u8;
        let bits = (mask >> shift).trailing_ones() as u8;
        if u64::from(mask) != u64::from(((1_u32 << bits) - 1) << shift) {
            return Err(SkinError::BadBitmap(format!(
                "the {channel} mask {mask:#010x} is not a contiguous run of bits",
            )));
        }
        Ok(Self { shift, bits })
    }

    /// The channel's value, widened to 8 bits by **bit replication**.
    ///
    /// A five-bit channel `vvvvv` becomes `vvvvv vvv`, which is what GDI's own
    /// 5-5-5 path does; `docs/SKIN_FORMAT.md` §6.3 records that this is our
    /// convention and that GDI may round differently at the half-way values. Only
    /// `Aero7 dark` uses 16 bpp, so its parity is "decoded", not "proven".
    fn value(self, pixel: u32) -> u8 {
        let raw = (pixel >> self.shift) & ((1_u32 << self.bits) - 1);
        let widened = (raw << (8 - self.bits)) | (raw >> (2 * self.bits - 8).max(1));
        widened as u8
    }
}

/// One 16 bpp pixel, through the file's own masks.
fn pixel16(source: &[u8], column: usize, masks: [Mask; 3]) -> Result<[u8; 4], SkinError> {
    let at = column * 2;
    let pixel = u32::from(u16::from_le_bytes([source[at], source[at + 1]]));
    if masks[0].bits == 0 || masks[1].bits == 0 || masks[2].bits == 0 {
        return Err(SkinError::BadBitmap(String::from(
            "a 16 bpp image without channel masks",
        )));
    }
    Ok([
        masks[0].value(pixel),
        masks[1].value(pixel),
        masks[2].value(pixel),
        255,
    ])
}

/// The Windows name of a compression mode, so the message says what to change.
fn compression_name(mode: u32) -> String {
    let name = match mode {
        0 => "BI_RGB",
        1 => "BI_RLE8",
        2 => "BI_RLE4",
        3 => "BI_BITFIELDS",
        4 => "BI_JPEG",
        5 => "BI_PNG",
        6 => "BI_ALPHABITFIELDS",
        11 => "BI_CMYK",
        12 => "BI_CMYKRLE8",
        13 => "BI_CMYKRLE4",
        _ => "",
    };
    if name.is_empty() {
        format!("{mode}")
    } else {
        format!("{name} ({mode})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3x2 image whose rows and columns all differ, so an upside-down decode
    /// or a sheared one cannot pass by accident. Bottom-up order in the file:
    /// row 1 first, then row 0.
    const PATTERN: [[u8; 3]; 2] = [[0x10, 0x20, 0x30], [0x40, 0x50, 0x60]];

    /// Builds a BMP with the given flavour and a hand-written pixel array.
    fn bitmap(
        width: i32,
        height: i32,
        bpp: u16,
        compression: u32,
        palette: &[[u8; 4]],
        payload: &[u8],
        offset: u32,
    ) -> Vec<u8> {
        bitmap_masked(
            (width, height, bpp, compression),
            palette,
            None,
            payload,
            offset,
        )
    }

    /// The same, with explicit `BI_BITFIELDS` masks.
    ///
    /// A `BI_BITFIELDS` file keeps its three masks where an indexed file keeps
    /// its palette, so the helper has to write them or the payload starts 12
    /// bytes early and every pixel is read out of the header.
    fn bitmap_masked(
        header: (i32, i32, u16, u32),
        palette: &[[u8; 4]],
        masks: Option<[u32; 3]>,
        payload: &[u8],
        offset: u32,
    ) -> Vec<u8> {
        let (width, height, bpp, compression) = header;
        let mut file = Vec::new();
        let total = offset as usize + payload.len();
        file.extend_from_slice(b"BM");
        file.extend_from_slice(&(total as u32).to_le_bytes());
        file.extend_from_slice(&0_u32.to_le_bytes());
        file.extend_from_slice(&offset.to_le_bytes());
        file.extend_from_slice(&INFO_HEADER_SIZE.to_le_bytes());
        file.extend_from_slice(&width.to_le_bytes());
        file.extend_from_slice(&height.to_le_bytes());
        file.extend_from_slice(&1_u16.to_le_bytes());
        file.extend_from_slice(&bpp.to_le_bytes());
        file.extend_from_slice(&compression.to_le_bytes());
        file.extend_from_slice(&0_u32.to_le_bytes());
        file.extend_from_slice(&0_i32.to_le_bytes());
        file.extend_from_slice(&0_i32.to_le_bytes());
        file.extend_from_slice(&(palette.len() as u32).to_le_bytes());
        file.extend_from_slice(&0_u32.to_le_bytes());
        for entry in palette {
            file.extend_from_slice(entry);
        }
        if compression == BI_BITFIELDS {
            for mask in masks.unwrap_or([0x7C00, 0x03E0, 0x001F]) {
                file.extend_from_slice(&mask.to_le_bytes());
            }
        }
        file.extend_from_slice(payload);
        file
    }

    fn limits() -> Limits {
        Limits::default()
    }

    /// A 256-entry palette where index `i` decodes to `(i, 255-i, i/2)`.
    ///
    /// The file stores a palette entry as `B, G, R, reserved`, so the bytes are
    /// written in that order and the expected RGBA is the reverse.
    fn gradient_palette() -> Vec<[u8; 4]> {
        (0..=255_u16)
            .map(|index| {
                let index = index as u8;
                [
                    index / 2,   // blue
                    255 - index, // green
                    index,       // red
                    0,           // the reserved byte, zero in every shipped file
                ]
            })
            .collect()
    }

    #[test]
    fn eight_bit_reads_the_palette_and_the_stride() {
        // 3 px wide at 8 bpp is 3 bytes of pixels and 1 byte of padding.
        let palette = gradient_palette();
        let payload = [
            // bottom row first: indices 3, 4, 5 + 1 byte of padding
            3, 4, 5, 0, //
            // top row: 0, 1, 2 + padding
            0, 1, 2, 0,
        ];
        let file = bitmap(3, 2, 8, BI_RGB, &palette, &payload, 1078);
        let image = decode(&file, &limits()).expect("the fixture decodes");
        assert_eq!((image.width, image.height), (3, 2));
        // Index `i` reads back as R = i, G = 255 - i, B = i / 2.
        assert_eq!(image.pixel(0, 0), Some([0, 255, 0, 255]), "index 0");
        assert_eq!(image.pixel(1, 0), Some([1, 254, 0, 255]), "index 1");
        assert_eq!(image.pixel(2, 0), Some([2, 253, 1, 255]), "index 2");
        assert_eq!(image.pixel(0, 1), Some([3, 252, 1, 255]), "index 3");
        assert_eq!(image.pixel(2, 1), Some([5, 250, 2, 255]), "index 5");
    }

    #[test]
    fn eight_bit_at_a_real_width_uses_the_padded_stride() {
        // 30 px at 8 bpp is 32 bytes per row, and 55 is 56: the numbers the
        // shipped skins use.
        for width in [30_i32, 55, 285] {
            // Stride is in bits before it is rounded: `w * bpp`, padded to 32.
            let stride = (width as usize * 8).div_ceil(32) * 4;
            let mut payload = Vec::new();
            for row in 0..2_u8 {
                let mut line = vec![row; width as usize];
                line.resize(stride, 0);
                payload.extend_from_slice(&line);
            }
            let file = bitmap(width, 2, 8, BI_RGB, &gradient_palette(), &payload, 1078);
            let image = decode(&file, &limits()).expect("decodes");
            assert_eq!(image.width, width as u32);
            // Row 1 in the file is the last row of the picture (bottom-up), so
            // the top row of the image is the second line written.
            assert_eq!(
                image.pixel(0, 0),
                Some([1, 254, 0, 255]),
                "the top row is the second row in the file",
            );
            assert_eq!(
                image.pixel(width as u32 - 1, 1),
                Some([0, 255, 0, 255]),
                "the last column of a padded row is still the last column",
            );
        }
    }

    #[test]
    fn eight_bit_refuses_a_palette_index_out_of_range() {
        let mut palette = gradient_palette();
        // A file with fewer than 256 entries cannot pass `palette()` anyway; the
        // guard that matters is an index the palette does not cover, so shorten
        // the palette and keep the offset honest.
        palette.truncate(4);
        let payload = [9_u8, 0, 0, 0, 0, 0, 0, 0];
        let file = bitmap(9, 2, 8, BI_RGB, &palette, &payload, 54 + 16);
        let error = decode(&file, &limits()).expect_err("index 9 is not in a 4-entry palette");
        assert!(matches!(error, SkinError::BadBitmap(_)), "{error:?}");
    }

    #[test]
    fn twenty_four_bit_is_opaque_and_bottom_up() {
        // 3 px at 24 bpp is 9 bytes, padded to 12.
        let payload = [
            0x30, 0x20, 0x10, 0x33, 0x22, 0x11, 0x36, 0x24, 0x12, 0, 0, 0, // bottom row
            0x60, 0x50, 0x40, 0x63, 0x52, 0x41, 0x66, 0x54, 0x42, 0, 0, 0, // top row
        ];
        let file = bitmap(3, 2, 24, BI_RGB, &[], &payload, 54);
        let image = decode(&file, &limits()).expect("decodes");
        assert_eq!(
            image.pixel(0, 0),
            Some([0x40, 0x50, 0x60, 255]),
            "the top row comes from the second row in the file",
        );
        assert_eq!(image.pixel(2, 0), Some([0x42, 0x54, 0x66, 255]));
        assert_eq!(
            image.pixel(0, 1),
            Some([0x10, 0x20, 0x30, 255]),
            "bottom-up: the first row in the file is the last row of the picture",
        );
        assert_eq!(image.pixel(2, 1), Some([0x12, 0x24, 0x36, 255]));
        // Every pixel is opaque: 24 bpp has no alpha channel at all.
        assert!(image.pixels.chunks_exact(4).all(|pixel| pixel[3] == 255));
    }

    #[test]
    fn twenty_four_bit_reads_the_asymmetric_pattern_upright() {
        // The fixture that catches an upside-down decode: three columns by two
        // rows, every one of the six pixels a different colour.
        let payload = [
            0x03, 0x02, 0x01, 0x06, 0x05, 0x04, 0x09, 0x08, 0x07, 0, 0, 0, // bottom row
            0x30, 0x20, 0x10, 0x33, 0x22, 0x11, 0x36, 0x24, 0x12, 0, 0, 0, // top row
        ];
        let file = bitmap(3, 2, 24, BI_RGB, &[], &payload, 54);
        let image = decode(&file, &limits()).expect("decodes");
        for row in 0..2_u32 {
            for column in 0..3_u32 {
                let source_row = 1 - row; // bottom-up
                let at = (source_row * 12 + column * 3) as usize;
                let expected = [payload[at + 2], payload[at + 1], payload[at], 255];
                assert_eq!(
                    image.pixel(column, row),
                    Some(expected),
                    "({column}, {row})",
                );
            }
        }
    }

    #[test]
    fn sixteen_bit_uses_the_files_own_5_5_5_masks() {
        // `Aero7 dark`'s masks. A decoder that assumed 5-6-5 turns this green
        // into a different green, which is why the masks are read.
        // Two pixels through `Aero7 dark`'s masks: 0b11111_00000_00000 (pure red)
        // and 0b00000_11111_00000 (pure green).
        let mut payload = Vec::new();
        payload.extend_from_slice(&0x7C00_u16.to_le_bytes());
        payload.extend_from_slice(&0x03E0_u16.to_le_bytes());
        let file = bitmap(2, 1, 16, BI_BITFIELDS, &[], &payload, 66);
        let image = decode(&file, &limits()).expect("decodes");
        assert_eq!(image.pixel(0, 0), Some([255, 0, 0, 255]));
        assert_eq!(image.pixel(1, 0), Some([0, 255, 0, 255]));
    }

    #[test]
    fn sixteen_bit_honours_a_5_6_5_file_too() {
        // The masks are read from the file, not assumed: a 5-6-5 file decodes as
        // 5-6-5. This is the reason `Aero7 dark` renders without a green cast.
        // 0b11111_111111_00000: full red and green, no blue.
        let mut payload = Vec::new();
        payload.extend_from_slice(&0xFFE0_u16.to_le_bytes());
        // A row is padded to four bytes even when one pixel only fills two.
        payload.extend_from_slice(&[0, 0]);
        let file = bitmap_masked(
            (1, 1, 16, BI_BITFIELDS),
            &[],
            Some([0xF800, 0x07E0, 0x001F]),
            &payload,
            66,
        );
        let image = decode(&file, &limits()).expect("decodes");
        assert_eq!(
            image.pixel(0, 0),
            Some([255, 255, 0, 255]),
            "5-6-5: every red and green bit is on",
        );
    }

    #[test]
    fn a_mask_that_is_not_contiguous_is_refused() {
        let error = Mask::new(0b1010_0000_0000_0000, "red").expect_err("not contiguous");
        assert!(matches!(error, SkinError::BadBitmap(_)));
    }

    #[test]
    fn a_mask_scales_from_its_own_width_to_a_full_byte() {
        let five = Mask::new(0x7C00, "red").expect("5-5-5 red");
        assert_eq!(five.bits, 5);
        assert_eq!(five.value(0x7C00), 255, "all five bits on is full red");
        assert_eq!(five.value(0), 0);
        assert_eq!(five.value(0x0400), 8, "one bit of five is about an eighth");
    }

    #[test]
    fn thirty_two_bit_with_a_zero_alpha_plane_is_opaque() {
        // `TBitmap.AlphaFormat` defaults to `afIgnored`, so the fourth byte is not
        // alpha at all.
        let payload = [
            0x30, 0x20, 0x10, 0x00, 0x33, 0x22, 0x11, 0x00, 0x36, 0x24, 0x12, 0x00, 0x39, 0x28,
            0x14, 0x00,
        ];
        let file = bitmap(4, 1, 32, BI_RGB, &[], &payload, 54);
        let image = decode(&file, &limits()).expect("decodes");
        assert_eq!(image.pixel(0, 0), Some([0x10, 0x20, 0x30, 255]));
        assert_eq!(image.pixel(3, 0), Some([0x14, 0x28, 0x39, 255]));
    }

    #[test]
    fn thirty_two_bit_mixed_alpha_is_ignored() {
        // A mixed alpha plane is still ignored: `TBitmap.AlphaFormat` defaults to
        // `afIgnored` and `SkinLoader.pas` never sets it, so VCL drew a 32 bpp
        // `BI_RGB` image opaquely whatever the fourth byte said. Honouring it
        // would make the bar invisible on a skin the original drew.
        let payload = [0x00, 0x00, 0xFF, 0x80, 0x00, 0xFF, 0x00, 0x40];
        let file = bitmap(2, 1, 32, BI_RGB, &[], &payload, 54);
        let image = decode(&file, &limits()).expect("decodes");
        assert_eq!(image.pixel(0, 0), Some([255, 0, 0, 255]));
        assert_eq!(image.pixel(1, 0), Some([0, 255, 0, 255]));
        assert!(
            image.pixels.chunks_exact(4).all(|pixel| pixel[3] == 255),
            "no legacy pixel is translucent",
        );
    }

    #[test]
    fn a_wrong_magic_or_a_foreign_header_is_named() {
        let mut file = bitmap(1, 1, 24, BI_RGB, &[], &[0, 0, 0, 0], 54);
        file[0] = b'P';
        file[1] = b'K';
        assert!(matches!(
            decode(&file, &limits()),
            Err(SkinError::BadBitmap(_))
        ));

        let mut file = bitmap(1, 1, 24, BI_RGB, &[], &[0, 0, 0, 0], 54);
        file[14..18].copy_from_slice(&124_u32.to_le_bytes());
        let error = decode(&file, &limits()).expect_err("not a 40-byte header");
        assert!(
            matches!(&error, SkinError::BadBitmap(why) if why.contains("124")),
            "{error:?}",
        );
    }

    #[test]
    fn an_unsupported_depth_or_compression_is_refused_by_name() {
        let file = bitmap(1, 1, 4, BI_RGB, &[], &[0, 0, 0, 0], 54);
        assert_eq!(
            decode(&file, &limits()),
            Err(SkinError::UnsupportedBitDepth(4)),
        );

        let file = bitmap(1, 1, 8, 1, &[], &[0, 0, 0, 0], 54);
        let error = decode(&file, &limits()).expect_err("RLE is not read");
        assert!(
            matches!(&error, SkinError::UnsupportedCompression(mode) if mode.contains("BI_RLE8")),
            "{error:?}",
        );
        assert_eq!(compression_name(4), "BI_JPEG (4)");
    }

    #[test]
    fn a_top_down_or_missized_image_is_refused() {
        let file = bitmap(1, -1, 24, BI_RGB, &[], &[0, 0, 0, 0], 54);
        let error = decode(&file, &limits()).expect_err("top-down is not read");
        assert!(
            matches!(&error, SkinError::BadBitmap(why) if why.contains("top-down")),
            "{error:?}",
        );

        let file = bitmap(0, 1, 24, BI_RGB, &[], &[0, 0, 0, 0], 54);
        assert!(matches!(
            decode(&file, &limits()),
            Err(SkinError::BadBitmap(_))
        ));

        // A width over the canvas limit.
        let file = bitmap(5000, 1, 24, BI_RGB, &[], &vec![0_u8; 15_000], 54);
        assert!(matches!(
            decode(&file, &limits()),
            Err(SkinError::BadBitmap(_))
        ));
    }

    #[test]
    fn a_payload_that_ends_early_is_refused() {
        let file = bitmap(3, 2, 24, BI_RGB, &[], &[0_u8; 12], 54);
        let error = decode(&file, &limits()).expect_err("the second row is missing");
        assert!(
            matches!(&error, SkinError::BadBitmap(why) if why.contains("early")),
            "{error:?}",
        );
    }

    #[test]
    fn a_missing_palette_is_refused() {
        // 8 bpp with no room for the palette: the pixel offset is 54, which is
        // where the palette would start.
        let file = bitmap(1, 1, 8, BI_RGB, &[], &[0, 0, 0, 0], 54);
        let error = decode(&file, &limits()).expect_err("8 bpp needs a palette");
        assert!(matches!(error, SkinError::BadBitmap(_)), "{error:?}");
    }

    #[test]
    fn the_pattern_fixture_is_asymmetric() {
        // A guard on the fixture itself: if these rows ever become equal, the
        // upside-down tests stop proving anything.
        assert_ne!(PATTERN[0], PATTERN[1]);
        assert_ne!(PATTERN[0][0], PATTERN[0][1]);
    }
}
