//! Writing an SVG skin (`docs/SKIN_FORMAT.md` §8.4).
//!
//! The writer turns pixels back into artwork the only honest way this project
//! allows: **runs, not guesses**. Every horizontal run of one colour becomes a
//! subpath, and runs that continue into the next row are merged downward, so a
//! flat 30×30 tile is one subpath rather than nine hundred. One `<path>` per
//! colour, sorted, with integer coordinates and `fill-rule="nonzero"`: at 1× that
//! is exact coverage, and at 2× it is the same geometry rather than a resampled
//! bitmap.
//!
//! The output is a pure function of its inputs — stable layout, stable parking,
//! stable attribute order, stable colour order — because "trace twice and compare
//! the bytes" is a test, not an aspiration.

use std::fmt::Write as _;

use avro_ui::skin::RgbaImage;

/// One picture of the sheet: where it goes and what it is.
pub(super) struct Cell<'a> {
    /// The picture's rect in the sheet canvas.
    pub rect: (u32, u32, u32, u32),
    /// The pixels, always opaque for a traced legacy skin.
    pub image: &'a RgbaImage,
}

/// A merged run of one colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Run {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    colour: [u8; 4],
}

/// Merges an image into runs, and groups them by colour.
///
/// The merge is downward only: a run continues into the next row when the x, the
/// width and the colour are all identical, which is what turns a gradient's rows
/// into a few tall rectangles instead of hundreds of one-row strips.
pub(super) fn runs(image: &RgbaImage) -> Vec<([u8; 4], Vec<Run>)> {
    // Keys of runs still open at the current row, with the row they began.
    let mut open: Vec<(u32, u32, [u8; 4], u32)> = Vec::new();
    // Finished runs, by colour.
    let mut finished: Vec<(u32, u32, u32, u32, [u8; 4])> = Vec::new();

    for y in 0..image.height {
        let mut current: Vec<(u32, u32, [u8; 4], u32)> = Vec::new();
        let mut x = 0;
        while x < image.width {
            let colour = image.pixel(x, y).unwrap_or([0, 0, 0, 255]);
            let start = x;
            x += 1;
            while x < image.width && image.pixel(x, y) == Some(colour) {
                x += 1;
            }
            let width = x - start;
            // Does this run continue one that was open on the previous row?
            let carried = open
                .iter()
                .find(|(ox, ow, oc, _)| *ox == start && *ow == width && *oc == colour)
                .map(|(_, _, _, from)| *from);
            current.push((start, width, colour, carried.unwrap_or(y)));
        }
        // Anything open that the current row did not continue is finished.
        for (x, width, colour, from) in &open {
            if !current
                .iter()
                .any(|(cx, cw, cc, _)| cx == x && cw == width && cc == colour)
            {
                finished.push((*x, *from, *width, y - from, *colour));
            }
        }
        open = current;
    }
    for (x, width, colour, from) in open {
        finished.push((x, from, width, image.height - from, colour));
    }

    // Group by colour, then order the groups and the runs inside them. Colour
    // order is numeric and run order is top-left first, so two runs of the writer
    // over the same pixels emit the same bytes.
    let mut grouped: Vec<([u8; 4], Vec<Run>)> = Vec::new();
    for (x, y, width, height, colour) in finished {
        let run = Run {
            x,
            y,
            width,
            height,
            colour,
        };
        match grouped.iter_mut().find(|(seen, _)| *seen == colour) {
            Some((_, list)) => list.push(run),
            None => grouped.push((colour, vec![run])),
        }
    }
    grouped.sort_by_key(|(colour, _)| *colour);
    for (_, list) in &mut grouped {
        list.sort_by_key(|run| (run.y, run.x));
    }
    grouped
}

/// The `<path>` elements for one picture's runs, in document order.
fn paths_of(image: &RgbaImage, indent: &str) -> String {
    let mut out = String::new();
    for (colour, list) in runs(image) {
        let [red, green, blue, alpha] = colour;
        let mut data = String::new();
        for run in list {
            // `M x y h width v height h -width z`: an integer rectangle walked
            // clockwise, so the winding is unambiguous at every scale.
            let _ = write!(
                data,
                "M{} {}h{}v{}h-{}z",
                run.x, run.y, run.width, run.height, run.width,
            );
        }
        let opacity = if alpha == 255 {
            String::new()
        } else {
            format!(r#" fill-opacity="{}""#, f32::from(alpha) / 255.0)
        };
        let _ = writeln!(
            out,
            r##"{indent}<path fill="#{red:02x}{green:02x}{blue:02x}"{opacity} fill-rule="nonzero" d="{data}"/>"##,
        );
    }
    out
}

/// A complete vector skin document.
///
/// `manifest` is written verbatim inside `<metadata>`; `cells` are the pictures,
/// painted in order. Coordinates are the sheet's own, integer-valued.
pub(super) fn document(canvas: (u32, u32), manifest: &str, art: &str) -> String {
    let (width, height) = canvas;
    let mut out = String::new();
    let _ = writeln!(out, r#"<?xml version="1.0" encoding="UTF-8"?>"#,);
    let _ = writeln!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:avro="{ns}" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#,
        ns = avro_ui::skin::AVRO_NAMESPACE,
    );
    let _ = writeln!(out, "  <metadata>");
    for line in manifest.lines() {
        let _ = writeln!(out, "    {line}");
    }
    let _ = writeln!(out, "  </metadata>");
    out.push_str(art);
    let _ = writeln!(out, "</svg>");
    out
}

/// Every cell's paths, with a comment naming the picture above each group.
///
/// Each group is wrapped in a `<g>` that translates it to its cell: the runs are
/// emitted in the picture's own coordinates, and the sheet's layout lives in one
/// place — the rect — rather than being added to every coordinate the tracer
/// writes.
pub(super) fn paths(cells: &[Cell<'_>]) -> String {
    let mut out = String::new();
    for (index, cell) in cells.iter().enumerate() {
        let _ = writeln!(
            out,
            "  <!-- picture {index}: {}x{} at {},{} -->",
            cell.image.width, cell.image.height, cell.rect.0, cell.rect.1,
        );
        let _ = writeln!(
            out,
            r#"  <g transform="translate({},{})">"#,
            cell.rect.0, cell.rect.1,
        );
        out.push_str(&paths_of(cell.image, "    "));
        let _ = writeln!(out, "  </g>");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, pixels: Vec<u8>) -> RgbaImage {
        RgbaImage {
            width,
            height,
            pixels,
        }
    }

    #[test]
    fn a_flat_image_is_one_run() {
        let pixels = [255, 0, 0, 255].repeat(4 * 3);
        let grouped = runs(&image(4, 3, pixels));
        assert_eq!(grouped.len(), 1, "one colour");
        assert_eq!(grouped[0].1.len(), 1, "one merged run");
        assert_eq!(grouped[0].1[0].width, 4);
        assert_eq!(grouped[0].1[0].height, 3);
    }

    #[test]
    fn two_colours_are_two_groups_and_the_boundary_is_exact() {
        // Left half red, right half blue, over four rows.
        let mut pixels = Vec::new();
        for _ in 0..4 {
            for x in 0..4 {
                if x < 2 {
                    pixels.extend_from_slice(&[255, 0, 0, 255]);
                } else {
                    pixels.extend_from_slice(&[0, 0, 255, 255]);
                }
            }
        }
        let grouped = runs(&image(4, 4, pixels));
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].0, [0, 0, 255, 255], "colours are sorted");
        assert_eq!(grouped[1].0, [255, 0, 0, 255]);
        for (_, list) in &grouped {
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].width, 2);
            assert_eq!(list[0].height, 4, "runs merge downward");
        }
    }

    #[test]
    fn a_checkerboard_does_not_merge() {
        let mut pixels = Vec::new();
        for y in 0..2 {
            for x in 0..2 {
                if (x + y) % 2 == 0 {
                    pixels.extend_from_slice(&[255, 255, 255, 255]);
                } else {
                    pixels.extend_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
        let grouped = runs(&image(2, 2, pixels));
        let total: usize = grouped.iter().map(|(_, list)| list.len()).sum();
        assert_eq!(total, 4, "every cell of a checkerboard stands alone");
    }

    #[test]
    fn the_document_is_stable_for_the_same_pixels() {
        let source = image(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 255]);
        let cell = Cell {
            rect: (0, 0, 2, 1),
            image: &source,
        };
        let cells = [cell];
        let first = document((2, 1), "<avro:skin/>", &paths(&cells));
        let second = document((2, 1), "<avro:skin/>", &paths(&cells));
        assert_eq!(first, second);
        assert!(first.contains(r##"fill="#010203""##));
    }
}
