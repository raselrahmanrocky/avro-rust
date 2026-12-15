//! The default skin's pixels, recorded (`docs/SKIN_FORMAT.md` §9).
//!
//! Three things are asserted here, and they fail for different reasons:
//!
//! * the **golden fingerprints** — 32 lines, one per picture, compared byte for
//!   byte against `fixtures/skins/default.golden`. A rasteriser upgrade moves
//!   them, which is the point: the artwork is only pixel-perfect for a pinned
//!   `resvg`/`usvg`/`tiny-skia`, so a change must be a deliberate regeneration.
//! * the **renderer pin** — the locked versions themselves, read from
//!   `Cargo.lock`, so a `cargo update` fails with a message explaining why.
//! * the **geometry** — the bar is 285×30 and the nine controls are where the
//!   original puts them, and draw equals hit.
//!
//! It needs nothing but the `skin` feature: no display, no window, no network.

use avro_ui::skin::{
    AssetRef, Assets, BUTTON_IDS, Limits, RgbaImage, State, fingerprint, load_any,
};

/// The traced `Default (Classic)` — the 32-picture skin the bar ships with.
const DEFAULT: &[u8] = include_bytes!("fixtures/skins/default.avroskin");

/// Its recorded fingerprints, one line per picture.
const GOLDEN: &str = include_str!("fixtures/skins/default.golden");

/// Every picture of a skin, in the golden's canonical order.
///
/// The order is the format's, not the file's: the background, then the nine
/// controls in [`BUTTON_IDS`] order, each control's states `normal`/`over`/`down`,
/// the mode's two labels, and the preview last. It is the order `avro-cli skin
/// golden` writes, and the two must not drift.
fn pictures(assets: &Assets, scale: u32) -> Vec<(String, u32, u32, RgbaImage)> {
    let mut found = Vec::new();
    let push = |found: &mut Vec<(String, u32, u32, RgbaImage)>,
                id: &str,
                state: State,
                label: Option<&str>| {
        let reference = AssetRef::new(id, state, label);
        if assets.is_whole_tile(&reference)
            && let Ok(image) = assets.image_at(&reference, scale)
        {
            found.push((
                format!("{id}\t{}\t{}", state.as_str(), label.unwrap_or("-")),
                image.width,
                image.height,
                image,
            ));
        }
    };
    // The backdrop is its own kind, not a state tile, so it is pushed directly.
    if let Ok(image) = assets.image_at(&AssetRef::new("background", State::Normal, None), scale) {
        found.push((
            String::from("background\tnormal\t-"),
            image.width,
            image.height,
            image,
        ));
    }
    for id in BUTTON_IDS {
        if id == "keyboard-mode" {
            // State first, then label: the golden's order is `(id, state, label)`,
            // which is what `avro-cli skin golden` writes.
            for state in [State::Normal, State::Over, State::Down] {
                for label in ["English", "বাংলা"] {
                    push(&mut found, id, state, Some(label));
                }
            }
        } else {
            for state in [State::Normal, State::Over, State::Down] {
                push(&mut found, id, state, None);
            }
        }
    }
    // The preview completes the sheet: a legacy file's 32nd picture.
    if let Some(preview) = assets.preview()
        && let Ok(image) = assets.image_at(&AssetRef::new("preview", State::Normal, None), scale)
    {
        let _ = preview;
        found.push((
            String::from("preview\tnormal\t-"),
            image.width,
            image.height,
            image,
        ));
    }
    found
}

/// The golden's data lines, with the header stripped.
fn golden_lines() -> Vec<&'static str> {
    GOLDEN
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect()
}

#[test]
fn the_default_skin_renders_its_thirty_two_pictures() {
    let limits = Limits::default();
    let assets = load_any(DEFAULT, &limits).expect("the fixture loads");
    let found = pictures(&assets, 1);
    assert_eq!(found.len(), 32, "30 states, the backdrop and the preview");
    assert_eq!(golden_lines().len(), 32, "the golden records all of them");
}

#[test]
fn every_picture_matches_its_golden_fingerprint() {
    let limits = Limits::default();
    let assets = load_any(DEFAULT, &limits).expect("the fixture loads");
    let found = pictures(&assets, 1);
    let expected = golden_lines();
    assert_eq!(found.len(), expected.len());
    for ((key, width, height, image), line) in found.iter().zip(&expected) {
        let expected = format!("{key}\t{width}\t{height}\t1\t{:016x}", fingerprint(image));
        assert_eq!(
            *line, expected,
            "a picture no longer matches default.golden.\n\
             If this change is deliberate — a rasteriser bump, or new artwork — \
             regenerate with `avro-cli skin golden fixtures/skins/default.avroskin \
             --write fixtures/skins/default.golden` and say why in the commit \
             (docs/DECISIONS.md R-D47).",
        );
    }
}

#[test]
fn the_renderer_versions_are_pinned_by_the_lockfile() {
    // The artwork is only pixel-perfect for a known rasteriser, so the versions
    // are part of the contract. Reading `Cargo.lock` at run time is what catches a
    // `cargo update` that changes anti-aliasing; a compile-time constant would only
    // record what this file believes.
    let lock = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("Cargo.lock");
    let text = std::fs::read_to_string(&lock).expect("Cargo.lock is readable");
    for (crate_name, expected) in [
        ("resvg", "0.47.0"),
        ("usvg", "0.47.0"),
        ("tiny-skia", "0.12.0"),
    ] {
        let versions = locked_versions(&text, crate_name);
        assert!(
            !versions.is_empty(),
            "`{crate_name}` is not in Cargo.lock; the pin cannot be checked",
        );
        assert!(
            versions.iter().any(|version| version == expected),
            "`{crate_name}` is no longer locked at {expected} (found {versions:?}).\n\
             The default skin's fingerprints were recorded against {expected}, so a \
             version change means regenerating the goldens deliberately — see \
             docs/DECISIONS.md R-D47 and run `avro-cli skin golden \
             fixtures/skins/default.avroskin --write fixtures/skins/default.golden`.",
        );
    }
}

/// Every version a `Cargo.lock` records for a crate, from its `[[package]]` blocks.
///
/// A tiny reader rather than a TOML dependency: the shape is fixed and the test
/// only needs one field. It answers with **all** the versions, because a lock can
/// hold two unrelated pins — `tiny-skia` appears as 0.12.0 (what `avro-ui` and
/// `resvg` use) and 0.11.4 (`sctk-adwaita`, Linux-only) — and a test that took the
/// first would pin the wrong one.
fn locked_versions(lock: &str, name: &str) -> Vec<String> {
    let mut versions = Vec::new();
    let mut lines = lock.lines();
    while let Some(line) = lines.next() {
        if line.trim() != format!("name = \"{name}\"") {
            continue;
        }
        if let Some(next) = lines.next()
            && let Some(rest) = next.trim().strip_prefix("version = \"")
            && let Some(version) = rest.strip_suffix('"')
        {
            versions.push(String::from(version));
        }
    }
    versions
}

#[test]
fn the_bar_is_285_by_30_and_the_controls_are_where_the_original_puts_them() {
    let limits = Limits::default();
    let assets = load_any(DEFAULT, &limits).expect("the fixture loads");
    assert_eq!(assets.bar_size(), (285, 30), "the default skin's bar");

    let expected = [
        ("avro-icon", 3, 0, 30, 30),
        ("keyboard-mode", 35, 0, 55, 22),
        ("keyboard-layout", 35, 22, 55, 8),
        ("layout-viewer", 92, 0, 30, 30),
        ("avro-mouse", 124, 0, 30, 30),
        ("tools", 156, 0, 30, 30),
        ("web", 188, 0, 30, 30),
        ("help", 220, 0, 30, 30),
        ("exit", 252, 0, 30, 30),
    ];
    assert_eq!(assets.buttons().len(), 9);
    for (id, x, y, width, height) in expected {
        let button = assets
            .buttons()
            .iter()
            .find(|button| button.id == id)
            .unwrap_or_else(|| panic!("{id} is declared"));
        assert_eq!(
            (button.draw.x, button.draw.y, button.draw.w, button.draw.h),
            (x, y, width, height),
            "{id}'s draw rect",
        );
        // The format's rule, measured on the fixture: a traced skin has no hit
        // rectangles, so a click is claimed where the picture is.
        assert_eq!(
            (button.hit.x, button.hit.y, button.hit.w, button.hit.h),
            (x, y, width, height),
            "{id}'s hit rect equals its draw rect",
        );
    }
}

#[test]
fn a_second_render_at_two_times_is_exactly_twice_the_size() {
    let limits = Limits::default();
    let assets = load_any(DEFAULT, &limits).expect("the fixture loads");
    let one = pictures(&assets, 1);
    let two = pictures(&assets, 2);
    assert_eq!(one.len(), two.len());
    for ((key, width, height, _), (_, wide, tall, _)) in one.iter().zip(&two) {
        assert_eq!((*wide, *tall), (width * 2, height * 2), "{key} at 2x");
    }
}
