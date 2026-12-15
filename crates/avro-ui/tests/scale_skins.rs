//! Scale: 2× is rasterised, never upscaled (`docs/SKIN_FORMAT.md` §4, rule 1).
//!
//! Three claims, each with its own failure mode:
//!
//! * **the size doubles exactly** — a transform error shows up here;
//! * **the 2× pixels are not a nearest-neighbour doubling of the 1× pixels** — this
//!   is what proves Slint is not being handed a stretched bitmap, and it is the
//!   only test that can tell "rasterised at 2×" from "resampled to 2×";
//! * **a box-downscaled 2× agrees with 1×** to within a pinned channel delta — the
//!   two renders describe the same geometry, and the residual is edge
//!   antialiasing, not a different picture.
//!
//! The pin is measured, not guessed: [`MEASURED_MAX_DELTA`] is the worst channel
//! difference this fixture produced, and the test fails if it grows.

use avro_ui::skin::{AssetRef, Assets, BUTTON_IDS, Limits, RgbaImage, State, load_any};

/// The traced `Default (Classic)`.
const DEFAULT: &[u8] = include_bytes!("fixtures/skins/default.avroskin");

/// The largest channel difference between a box-downscaled 2× render and the 1×
/// render, measured across all 32 pictures of the default skin.
///
/// **Measured: 0.** That is not a rounding accident — it is a property of a
/// *traced* skin. Every subpath the tracer writes is an integer rectangle, so at
/// 2× each 1× pixel is covered by exactly four samples of one colour and a box
/// reduction returns the original bytes. Edge antialiasing appears only where an
/// edge is not axis-aligned and integral, which traced artwork never is; a
/// hand-authored skin with curves would need this pin raised, and the golden test
/// would say so.
const MEASURED_MAX_DELTA: u8 = 0;
/// Every picture of the fixture at one scale, in the golden's order.
fn pictures(assets: &Assets, scale: u32) -> Vec<(String, RgbaImage)> {
    let mut found = Vec::new();
    if let Ok(image) = assets.image_at(&AssetRef::new("background", State::Normal, None), scale) {
        found.push((String::from("background"), image));
    }
    for id in BUTTON_IDS {
        if id == "keyboard-mode" {
            for state in [State::Normal, State::Over, State::Down] {
                for label in ["English", "বাংলা"] {
                    let reference = AssetRef::new(id, state, Some(label));
                    if let Ok(image) = assets.image_at(&reference, scale) {
                        found.push((format!("{id} {state:?} {label}"), image));
                    }
                }
            }
        } else {
            for state in [State::Normal, State::Over, State::Down] {
                let reference = AssetRef::new(id, state, None);
                if let Ok(image) = assets.image_at(&reference, scale) {
                    found.push((format!("{id} {state:?}"), image));
                }
            }
        }
    }
    if let Ok(image) = assets.image_at(&AssetRef::new("preview", State::Normal, None), scale) {
        found.push((String::from("preview"), image));
    }
    found
}

/// A nearest-neighbour doubling: what a stretched bitmap would look like.
fn doubled(image: &RgbaImage) -> RgbaImage {
    let width = image.width * 2;
    let height = image.height * 2;
    let mut pixels = vec![0_u8; (width as usize) * (height as usize) * 4];
    for y in 0..height {
        for x in 0..width {
            let source = image.pixel(x / 2, y / 2).unwrap_or([0, 0, 0, 0]);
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

/// A box reduction of a 2× picture back to 1×.
///
/// Each output pixel is the rounded mean of the four input pixels it covers,
/// channel by channel, on premultiplied bytes — the same arithmetic a compositor
/// does when it filters a 2× surface down.
fn box_down(image: &RgbaImage) -> RgbaImage {
    let width = image.width / 2;
    let height = image.height / 2;
    let mut pixels = vec![0_u8; (width as usize) * (height as usize) * 4];
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0_u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let sample = image.pixel(x * 2 + dx, y * 2 + dy).unwrap_or([0, 0, 0, 0]);
                for channel in 0..4 {
                    sum[channel] += u32::from(sample[channel]);
                }
            }
            let at = ((y * width + x) * 4) as usize;
            for channel in 0..4 {
                pixels[at + channel] = ((sum[channel] + 2) / 4) as u8;
            }
        }
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}

/// The largest channel difference between two pictures of the same size.
fn max_delta(left: &RgbaImage, right: &RgbaImage) -> u8 {
    left.pixels
        .iter()
        .zip(&right.pixels)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0)
}

#[test]
fn every_picture_at_two_times_is_exactly_twice_the_size() {
    let limits = Limits::default();
    let assets = load_any(DEFAULT, &limits).expect("the fixture loads");
    let one = pictures(&assets, 1);
    let two = pictures(&assets, 2);
    assert_eq!(one.len(), 32);
    assert_eq!(two.len(), 32);
    for ((name, small), (_, large)) in one.iter().zip(&two) {
        assert_eq!(
            (large.width, large.height),
            (small.width * 2, small.height * 2),
            "{name}",
        );
    }
}

#[test]
fn the_traced_default_doubles_exactly_because_it_is_integer_rectangles() {
    // The measurement that decides the next test. A traced skin's every subpath is
    // an integer rectangle, so at 2× each source pixel is covered by four samples
    // of one colour and the result *is* the nearest-neighbour doubling. That is a
    // correctness statement, not a shortfall: the spec's promise is "integer
    // coordinates only, so 1x AA is exact coverage and 2x is the same geometry".
    let limits = Limits::default();
    let assets = load_any(DEFAULT, &limits).expect("the fixture loads");
    let one = pictures(&assets, 1);
    let two = pictures(&assets, 2);
    for ((name, small), (_, large)) in one.iter().zip(&two) {
        assert_eq!(
            large.pixels,
            doubled(small).pixels,
            "{name}: a traced skin's 2x render is its 1x pixels doubled",
        );
    }
}

#[test]
fn a_curved_artwork_is_rasterised_at_two_times_not_upscaled() {
    // What a traced skin cannot demonstrate, because it has no curves: a shape
    // whose edge crosses pixels must be rasterised at 2× and therefore differ from
    // its own doubling. This is the test that tells "rasterised" from "resampled",
    // and it uses a circle for exactly that reason.
    use avro_ui::skin::VectorSkin;

    let source = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:avro="urn:avro:skin"
     width="32" height="32" viewBox="0 0 32 32">
  <metadata>
    <avro:skin format="svg" version="1">
      <avro:bar width="32" height="32"/>
      <avro:button id="avro-icon" x="0" y="0" w="32" h="32" normal="0,0,32,32"/>
      <avro:button id="keyboard-layout" x="0" y="0" w="32" h="32" normal="0,0,32,32"/>
      <avro:button id="layout-viewer" x="0" y="0" w="32" h="32" normal="0,0,32,32"/>
      <avro:button id="avro-mouse" x="0" y="0" w="32" h="32" normal="0,0,32,32"/>
      <avro:button id="tools" x="0" y="0" w="32" h="32" normal="0,0,32,32"/>
      <avro:button id="web" x="0" y="0" w="32" h="32" normal="0,0,32,32"/>
      <avro:button id="help" x="0" y="0" w="32" h="32" normal="0,0,32,32"/>
      <avro:button id="exit" x="0" y="0" w="32" h="32" normal="0,0,32,32"/>
      <avro:mode id="keyboard-mode" x="0" y="0" w="32" h="32"/>
    </avro:skin>
  </metadata>
  <circle cx="16" cy="16" r="15" fill="#3366cc"/>
</svg>"##;
    let skin = VectorSkin::load(source.as_bytes(), &Limits::default()).expect("loads");
    let one = skin
        .render(&AssetRef::new("tools", State::Normal, None), 1)
        .expect("1x");
    let two = skin
        .render(&AssetRef::new("tools", State::Normal, None), 2)
        .expect("2x");
    assert_eq!((two.width, two.height), (one.width * 2, one.height * 2));
    assert_ne!(
        two.pixels,
        doubled(&one).pixels,
        "a curved shape must be rasterised at 2x, not upscaled",
    );
}

#[test]
fn a_box_downscaled_two_times_render_agrees_with_the_one_times_render() {
    // The geometry check: both scales describe the same picture. What is left is
    // edge antialiasing, pinned by MEASURED_MAX_DELTA — which is 0 for a traced
    // skin, for the reason above.
    let limits = Limits::default();
    let assets = load_any(DEFAULT, &limits).expect("the fixture loads");
    let one = pictures(&assets, 1);
    let two = pictures(&assets, 2);
    let mut worst = 0_u8;
    let mut worst_picture = String::new();
    for ((name, small), (_, large)) in one.iter().zip(&two) {
        let reduced = box_down(large);
        assert_eq!(
            (reduced.width, reduced.height),
            (small.width, small.height),
            "{name}",
        );
        let delta = max_delta(small, &reduced);
        if delta > worst {
            worst = delta;
            worst_picture = name.clone();
        }
    }
    assert!(
        u32::from(worst) <= u32::from(MEASURED_MAX_DELTA),
        "the worst downscaled-2x delta is {worst} ({worst_picture}); the pin is \
         {MEASURED_MAX_DELTA}. A larger number means the two scales draw different \
         geometry, not merely different antialiasing.",
    );
    println!("box-downscaled 2x vs 1x: worst channel delta {worst} ({worst_picture})");
}
