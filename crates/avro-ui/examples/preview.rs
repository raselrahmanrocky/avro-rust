//! Renders the candidate card to PNG files, so its layout and Bengali
//! typography can be checked on any operating system.
//!
//! The card is drawn by `avro-ui` alone, so this example is the whole visual
//! test: no text service, no COM, no Windows. Run it with an output directory:
//!
//! ```text
//! cargo run -p avro-ui --example preview -- target/preview
//! ```
//!
//! It writes one PNG per batch, in both themes, and prints the card's logical
//! size and its click regions.

use std::path::PathBuf;

use avro_ui::candidate_model::{CandidateViewModel, ThemeMode, WidthSizingPolicy};
use avro_ui::renderer::{CandidateRenderer, RenderOptions, RenderedPopup};
use tiny_skia::{IntSize, Pixmap};

/// One batch of candidates to paint.
struct Batch {
    /// The file name, without the extension.
    name: &'static str,
    /// The candidates, in the engine's order.
    items: &'static [&'static str],
    /// The row the card highlights.
    active: usize,
    /// How the card decides its width.
    policy: WidthSizingPolicy,
}

/// The batches the preview paints: short words, long compounds, and a list long
/// enough to page.
const BATCHES: &[Batch] = &[
    Batch {
        name: "short",
        items: &["আলো", "আমা", "আজ", "আগামী", "আমহাঁড়ি", "আনন্দ"],
        active: 0,
        policy: WidthSizingPolicy::FitVisiblePage,
    },
    Batch {
        name: "long",
        items: &[
            "বিশ্ববিদ্যালয়সমূহ",
            "সংবিধানসম্মতভাবে",
            "অমর্ত্য",
            "অ্যাম্বার",
            "আমহাঁড়ি",
            "আলো",
        ],
        active: 2,
        policy: WidthSizingPolicy::FitVisiblePage,
    },
    Batch {
        name: "long-word",
        // The bug report's shape: a last row longer than the old 420 px cap.
        // The card must grow to the whole word instead of drawing `পনেরো…`.
        items: &["আকাশ", "আগুন", "আমার", "আমরা", "আশা", "পনেরোশোলো"],
        active: 5,
        policy: WidthSizingPolicy::FitVisiblePage,
    },
    Batch {
        name: "very-long-word",
        // Wider than a phone screen and wider than the old cap, to show that
        // only the caller's monitor limit shortens a word.
        items: &["আলো", "বিশ্ববিদ্যালয়সমূহ", "সংবিধানসম্মতভাবেঅতিরিক্তলম্বাশব্দ"],
        active: 2,
        policy: WidthSizingPolicy::FitVisiblePage,
    },
    Batch {
        name: "short-page",
        // Seven candidates are two pages, and the second page holds one row:
        // the card must still show all its dots without clipping.
        items: &["আলো", "আমা", "আজ", "আগামী", "আমহাঁড়ি", "আনন্দ", "আকাশ"],
        active: 6,
        policy: WidthSizingPolicy::FitVisiblePage,
    },
    Batch {
        name: "deep-page",
        // Four pages, the last one a single row: the rail is taller than one
        // row, so the card grows to it instead of clipping the dots.
        items: &[
            "আলো",
            "আমা",
            "আজ",
            "আগামী",
            "আমহাঁড়ি",
            "আনন্দ",
            "আকাশ",
            "আগুন",
            "আমার",
            "আমরা",
            "আশা",
            "আলাপ",
            "আম",
            "আমি",
            "আর",
            "আসা",
            "আহা",
            "আকা",
            "অমর্ত্য",
        ],
        active: 18,
        policy: WidthSizingPolicy::FitVisiblePage,
    },
    Batch {
        name: "paged",
        items: &[
            "আলো",
            "আমা",
            "আজ",
            "আগামী",
            "আমহাঁড়ি",
            "আনন্দ",
            "আকাশ",
            "আগুন",
            "আমার",
            "আমরা",
            "আশা",
            "আলাপ",
            "আম",
            "আমি",
            "আর",
            "আসা",
            "আহা",
            "আকা",
        ],
        active: 8,
        policy: WidthSizingPolicy::FitVisiblePage,
    },
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("avro-ui-preview"));
    std::fs::create_dir_all(&directory)?;

    let mut renderer = CandidateRenderer::new();
    println!("family: {}", renderer.family());

    for batch in BATCHES {
        let mut view = CandidateViewModel::new();
        view.set_items(
            batch.items.iter().map(|word| (*word).to_owned()).collect(),
            batch.active,
        );
        for (theme, suffix) in [(ThemeMode::Light, "light"), (ThemeMode::Dark, "dark")] {
            let options = RenderOptions::new(theme).with_policy(batch.policy);
            let popup = renderer.render(&view, options);
            let path = directory.join(format!("{}-{suffix}.png", batch.name));
            save(&popup, &path)?;
            println!(
                "{}: page {} of {}, card {:.1}x{:.1} logical, {}x{} px, {} regions -> {}",
                batch.name,
                view.page() + 1,
                view.total_pages(),
                popup.logical_card_size.0,
                popup.logical_card_size.1,
                popup.width_px,
                popup.height_px,
                popup.hit_regions.len(),
                path.display()
            );
        }
    }
    Ok(())
}

/// Writes one painted card as a PNG file.
fn save(popup: &RenderedPopup, path: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
    let size = IntSize::from_wh(popup.width_px, popup.height_px).ok_or("the bitmap has no size")?;
    let pixmap =
        Pixmap::from_vec(popup.pixels_rgba.clone(), size).ok_or("the bitmap is malformed")?;
    pixmap.save_png(path)?;
    Ok(())
}
