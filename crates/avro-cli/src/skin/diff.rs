//! `avro-cli skin diff` — exact pixel comparison between two skins
//! (`docs/SKIN_FORMAT.md` §8.3).
//!
//! "Pixel-perfect" is a measurement, so this command measures the only thing that
//! can be measured: per picture, how many premultiplied bytes differ and where the
//! first difference is. It is deliberately **not** a mean squared error: an MSE
//! of 0.4 looks like success and is a wrong pixel, and a bar loses trust one pixel
//! at a time.

use std::path::Path;
use std::process::ExitCode;

use avro_ui::skin::Limits;

use super::{Picture, load};

/// How one comparison came out.
struct Outcome {
    name: String,
    differing: u64,
    total: u64,
    first: Option<(u32, u32, [u8; 4], [u8; 4])>,
    size_mismatch: Option<((u32, u32), (u32, u32))>,
}

impl Outcome {
    fn identical(&self) -> bool {
        self.differing == 0 && self.size_mismatch.is_none()
    }
}

/// `avro-cli skin diff <a> <b> [--scale 1|2] [--out <dir>]`.
pub(super) fn run(args: &[String]) -> Result<ExitCode, String> {
    let mut scale = 1_u32;
    let mut out = None;
    let mut positional = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        index += 1;
        match arg {
            "--scale" => {
                let value = args
                    .get(index)
                    .ok_or_else(|| String::from("`--scale` needs a value"))?;
                index += 1;
                scale = value
                    .parse::<u32>()
                    .map_err(|_| format!("`--scale {value}` is not a number"))?;
                if scale == 0 {
                    return Err(String::from("`--scale` must be at least 1"));
                }
            }
            "--out" => {
                let value = args
                    .get(index)
                    .ok_or_else(|| String::from("`--out` needs a directory"))?;
                index += 1;
                out = Some(value.clone());
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown option `{other}`"));
            }
            other => positional.push(other.to_owned()),
        }
    }
    let [left, right] = positional.as_slice() else {
        return Err(String::from("`skin diff` needs exactly two skins"));
    };

    let limits = Limits::default();
    let left_assets = load(Path::new(left), &limits)?;
    let right_assets = load(Path::new(right), &limits)?;
    let left_pictures = super::pictures_at(&left_assets, scale)?;
    let right_pictures = super::pictures_at(&right_assets, scale)?;

    let outcomes = compare(&left_pictures, &right_pictures);

    println!("avro-cli skin diff (scale {scale}x)");
    println!("  a: {left} ({})", left_assets.format());
    println!("  b: {right} ({})", right_assets.format());
    println!(
        "  {:<28} {:>10} {:>10}  first",
        "picture", "differing", "pixels"
    );
    let mut bad = 0_u64;
    for outcome in &outcomes {
        let first = match (&outcome.size_mismatch, outcome.first) {
            (Some((a, b)), _) => format!("size {}x{} vs {}x{}", a.0, a.1, b.0, b.1),
            (None, Some((x, y, a, b))) => format!(
                "({x},{y}) [{},{},{},{}] vs [{},{},{},{}]",
                a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3],
            ),
            (None, None) => String::from("-"),
        };
        println!(
            "  {:<28} {:>10} {:>10}  {}",
            outcome.name, outcome.differing, outcome.total, first,
        );
        bad += outcome.differing;
    }
    if let Some(dir) = out {
        write_report(Path::new(&dir), &outcomes)?;
    }

    let pictures = outcomes.len();
    if bad == 0 && outcomes.iter().all(Outcome::identical) {
        println!("  ok: {pictures} pictures, 0 differing pixels");
        Ok(ExitCode::SUCCESS)
    } else {
        println!("  differs: {pictures} pictures, {bad} differing pixels");
        Ok(ExitCode::from(1))
    }
}

/// Compares two picture lists by key.
///
/// A picture on one side only is reported as a mismatch of its whole size: a
/// skin that lost a state is not "identical apart from a missing row".
fn compare(left: &[Picture], right: &[Picture]) -> Vec<Outcome> {
    let mut outcomes = Vec::new();
    for a in left {
        match right
            .iter()
            .find(|b| b.id == a.id && b.state == a.state && b.label == a.label)
        {
            Some(b) => outcomes.push(compare_one(&a.describe(), &a.image, &b.image)),
            None => outcomes.push(Outcome {
                name: a.describe(),
                differing: u64::from(a.image.width) * u64::from(a.image.height),
                total: u64::from(a.image.width) * u64::from(a.image.height),
                first: None,
                size_mismatch: Some(((a.image.width, a.image.height), (0, 0))),
            }),
        }
    }
    for b in right {
        if !left
            .iter()
            .any(|a| a.id == b.id && a.state == b.state && a.label == b.label)
        {
            outcomes.push(Outcome {
                name: b.describe(),
                differing: u64::from(b.image.width) * u64::from(b.image.height),
                total: u64::from(b.image.width) * u64::from(b.image.height),
                first: None,
                size_mismatch: Some(((0, 0), (b.image.width, b.image.height))),
            });
        }
    }
    outcomes
}

/// Compares one pair of rasters, byte for byte.
fn compare_one(
    name: &str,
    left: &avro_ui::skin::RgbaImage,
    right: &avro_ui::skin::RgbaImage,
) -> Outcome {
    if (left.width, left.height) != (right.width, right.height) {
        return Outcome {
            name: String::from(name),
            differing: u64::from(left.width.max(right.width))
                * u64::from(left.height.max(right.height)),
            total: u64::from(left.width.max(right.width))
                * u64::from(left.height.max(right.height)),
            first: None,
            size_mismatch: Some(((left.width, left.height), (right.width, right.height))),
        };
    }
    let mut differing = 0_u64;
    let mut first = None;
    for y in 0..left.height {
        for x in 0..left.width {
            let a = left.pixel(x, y).unwrap_or([0; 4]);
            let b = right.pixel(x, y).unwrap_or([0; 4]);
            if a != b {
                differing += 1;
                if first.is_none() {
                    first = Some((x, y, a, b));
                }
            }
        }
    }
    Outcome {
        name: String::from(name),
        differing,
        total: u64::from(left.width) * u64::from(left.height),
        first,
        size_mismatch: None,
    }
}

/// Writes a plain-text report per picture, so a failure can be read later.
fn write_report(dir: &Path, outcomes: &[Outcome]) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|error| format!("cannot create `{}`: {error}", dir.display()))?;
    let path = dir.join("diff.txt");
    let mut text = String::new();
    for outcome in outcomes {
        text.push_str(&format!(
            "{}: {} of {} differ\n",
            outcome.name, outcome.differing, outcome.total,
        ));
        if let Some((x, y, a, b)) = outcome.first {
            text.push_str(&format!(
                "  first at ({x},{y}): [{},{},{},{}] vs [{},{},{},{}]\n",
                a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3],
            ));
        }
    }
    std::fs::write(&path, text)
        .map_err(|error| format!("cannot write `{}`: {error}", path.display()))?;
    Ok(())
}
