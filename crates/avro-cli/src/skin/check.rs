//! `avro-cli skin check` — the gate a skin author runs
//! (`docs/SKIN_FORMAT.md` §8.2).
//!
//! It validates the file, rasterises every picture at 1×, and prints one row per
//! picture. Two things it insists on beyond "it loaded":
//!
//! * **every picture is exactly its control's size**, because a tile that is one
//!   pixel short would be resampled by the bar, and a resampled tile is a soft
//!   bar;
//! * **every pixel is opaque**, because a hole in a tile is the failure mode the
//!   whole format keeps designing against: a legacy tile carries its own
//!   background, so a translucent pixel shows the desktop through the bar.
//!
//! Exit code 2 on any problem, 0 when every row is `ok`.

use std::path::Path;
use std::process::ExitCode;

use avro_ui::skin::Limits;

use super::{Picture, load, pictures_at};

/// `avro-cli skin check <file.avroskin>...`.
pub(super) fn run(args: &[String]) -> Result<ExitCode, String> {
    let paths: Vec<&String> = args.iter().filter(|arg| !arg.starts_with('-')).collect();
    if paths.is_empty() {
        return Err(String::from("`skin check` needs at least one skin file"));
    }

    println!("avro-cli skin check");
    let mut problems = 0_usize;
    for path in paths {
        let limits = Limits::default();
        let assets = match load(Path::new(path), &limits) {
            Ok(assets) => assets,
            Err(error) => {
                println!("  {path}: {error}");
                problems += 1;
                continue;
            }
        };
        let (bar_w, bar_h) = assets.bar_size();
        println!(
            "  {path} ({} skin, bar {bar_w}x{bar_h}, {} controls)",
            assets.format(),
            assets.buttons().len(),
        );
        let pictures = match pictures_at(&assets, 1) {
            Ok(pictures) => pictures,
            Err(error) => {
                println!("    {error}");
                problems += 1;
                continue;
            }
        };
        println!(
            "    {:<28} {:>14} {:>9}  verdict",
            "picture", "rect", "pixels"
        );
        for picture in &pictures {
            let verdict = verdict(picture);
            if verdict != "ok" {
                problems += 1;
            }
            println!(
                "    {:<28} {:>14} {:>9}  {}",
                picture.describe(),
                format!(
                    "{},{},{},{}",
                    picture.rect.x, picture.rect.y, picture.rect.w, picture.rect.h,
                ),
                format!("{}x{}", picture.image.width, picture.image.height),
                verdict,
            );
        }
    }

    if problems == 0 {
        println!("  ok: 0 problems");
        Ok(ExitCode::SUCCESS)
    } else {
        println!("  {problems} problem(s)");
        Ok(ExitCode::from(2))
    }
}

/// One row's verdict: `ok`, or why not.
///
/// The size check compares against the control's rect, not against the sheet
/// rectangle the picture may have been carved from: a picture that is 30×30 but
/// declared as a 55×22 control is a picture the bar will stretch.
fn verdict(picture: &Picture) -> String {
    let expected = if picture.rect.w == 0 || picture.rect.h == 0 {
        None
    } else {
        Some((picture.rect.w, picture.rect.h))
    };
    if let Some((w, h)) = expected
        && (picture.image.width, picture.image.height) != (w, h)
        && picture.id != "background"
        && picture.id != "preview"
    {
        return format!(
            "wrong size: {}x{}, the control is {w}x{h}",
            picture.image.width, picture.image.height,
        );
    }
    let total = u64::from(picture.image.width) * u64::from(picture.image.height);
    if total == 0 {
        return String::from("empty");
    }
    let mut translucent = 0_u64;
    for y in 0..picture.image.height {
        for x in 0..picture.image.width {
            if picture.image.pixel(x, y).is_some_and(|p| p[3] != 255) {
                translucent += 1;
            }
        }
    }
    if translucent > 0 {
        return format!("{translucent} of {total} pixels are not opaque");
    }
    String::from("ok")
}
