//! Geometry: what is drawn is what is clicked (`docs/SKIN_FORMAT.md` §3.4).
//!
//! Two models are pinned here, because they answer different questions:
//!
//! * the **traced default** — nine controls, and draw == hit for all nine, because
//!   the legacy format has no hit rectangles and the tracer writes none;
//! * the **built-in bar** — the same nine, with exactly one difference: the
//!   emblem's hit rect is `0,0,36,30` against a `3,0,30,30` picture, which is the
//!   original's 36-pixel menu gutter and the one place the two rectangles are
//!   deliberately not equal.
//!
//! A hit rect that drifts from its draw rect is a button that lights up in one
//! place and reacts in another; these are the numbers that must not move.

use avro_ui::skin::{Assets, BUTTON_IDS, Limits, load_any};

/// The traced `Default (Classic)`.
const DEFAULT: &[u8] = include_bytes!("fixtures/skins/default.avroskin");

/// The nine ids, in the bar's order, with the default skin's rectangles.
const EXPECTED: [(&str, u32, u32, u32, u32); 9] = [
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

#[test]
fn the_traced_default_declares_all_nine_controls_in_order() {
    let limits = Limits::default();
    let assets = load_any(DEFAULT, &limits).expect("the fixture loads");
    let ids: Vec<&str> = assets
        .buttons()
        .iter()
        .map(|button| button.id.as_str())
        .collect();
    assert_eq!(ids, BUTTON_IDS, "the nine ids, in the bar's order");
}

#[test]
fn draw_equals_hit_for_every_control_of_the_traced_default() {
    let limits = Limits::default();
    let assets = load_any(DEFAULT, &limits).expect("the fixture loads");
    for (id, x, y, width, height) in EXPECTED {
        let button = assets
            .buttons()
            .iter()
            .find(|button| button.id == id)
            .unwrap_or_else(|| panic!("{id} is declared"));
        assert_eq!(
            (button.draw.x, button.draw.y, button.draw.w, button.draw.h),
            (x, y, width, height),
            "{id}: draw rect",
        );
        assert_eq!(
            (button.hit.x, button.hit.y, button.hit.w, button.hit.h),
            (x, y, width, height),
            "{id}: a traced skin has no hit gutter, so hit equals draw",
        );
    }
}

#[cfg(feature = "topbar")]
#[test]
fn the_built_in_bar_is_the_same_nine_rectangles() {
    // The built-in model lives in the `.slint` file; this is the Rust half of the
    // same table, and the two are checked against each other by the unit tests in
    // `src/topbar.rs`.
    let report = avro_ui::topbar::builtin_report();
    assert_eq!(report.bar, (285, 30));
    assert_eq!(report.controls.len(), 9);
    for ((id, x, y, width, height), control) in EXPECTED.iter().zip(&report.controls) {
        assert_eq!(control.id, *id);
        assert_eq!(control.draw, (*x, *y, *width, *height), "{id}");
        if *id == "avro-icon" {
            // The one deliberate difference: the original's 36 px menu gutter.
            assert_eq!(control.hit, (0, 0, 36, 30));
            assert_ne!(control.draw, control.hit);
        } else {
            assert_eq!(control.hit, control.draw, "{id}: hit equals draw");
        }
    }
}

#[cfg(feature = "topbar")]
#[test]
fn the_emblem_is_the_only_control_whose_rectangles_differ() {
    // Stated as a property, so a future skin that widens a hit rect is caught
    // here rather than by a user clicking a dead strip.
    let report = avro_ui::topbar::builtin_report();
    let differing: Vec<&str> = report
        .controls
        .iter()
        .filter(|control| control.draw != control.hit)
        .map(|control| control.id.as_str())
        .collect();
    assert_eq!(differing, ["avro-icon"]);
}

#[test]
fn the_skin_that_is_loaded_decides_the_bar_size() {
    // Not a constant anywhere: the default's own bar is 285x30, and a second
    // fixture with a different size must produce a different answer.
    let limits = Limits::default();
    let assets: Assets = load_any(DEFAULT, &limits).expect("the fixture loads");
    assert_eq!(assets.bar_size(), (285, 30));

    let taller = String::from_utf8(DEFAULT.to_vec()).expect("the fixture is UTF-8");
    let taller = taller.replace(
        r#"<avro:bar width="285" height="30">"#,
        r#"<avro:bar width="288" height="32">"#,
    );
    // Only the declaration is rewritten; the sheet and the rects stay, so this
    // fails to load rather than silently pretending — which is the point: the bar
    // size is read from the skin, never assumed.
    assert!(
        load_any(taller.as_bytes(), &limits).is_err(),
        "a bar declaration that disagrees with the controls is refused",
    );
}
