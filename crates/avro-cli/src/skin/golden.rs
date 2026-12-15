//! `avro-cli skin golden` — the pixel fingerprints a change must not move
//! (`docs/SKIN_FORMAT.md` §9).
//!
//! The default skin's artwork is only "pixel-perfect" for a pinned rasteriser, so
//! what has to be recorded is not a picture but a **number per picture**: a
//! fingerprint over the premultiplied bytes at one scale. Thirty-two lines, in the
//! sheet's canonical order, with the size in each line so a resize cannot pass as
//! a colour change.
//!
//! `--write` records; `--check` compares and exits 2 on any difference. The test in
//! `crates/avro-ui/tests` runs the check under `--features skin`, with no display,
//! so a rasteriser upgrade fails there rather than in someone's eyes.

use std::path::Path;
use std::process::ExitCode;

use avro_ui::skin::{Limits, fingerprint};

use super::{Picture, load, pictures_at};

/// `avro-cli skin golden <file.avroskin> --write <file> | --check <file>`.
pub(super) fn run(args: &[String]) -> Result<ExitCode, String> {
    let mut write = None;
    let mut check = None;
    let mut scale = 1_u32;
    let mut positional = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        index += 1;
        match arg {
            "--write" | "--check" | "--scale" => {
                let value = args
                    .get(index)
                    .ok_or_else(|| format!("`{arg}` needs a value"))?;
                index += 1;
                match arg {
                    "--write" => write = Some(value.clone()),
                    "--check" => check = Some(value.clone()),
                    _ => {
                        scale = value
                            .parse::<u32>()
                            .map_err(|_| format!("`--scale {value}` is not a number"))?;
                        if scale == 0 {
                            return Err(String::from("`--scale` must be at least 1"));
                        }
                    }
                }
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown option `{other}`"));
            }
            other => positional.push(other.to_owned()),
        }
    }
    let file = positional
        .first()
        .cloned()
        .ok_or_else(|| String::from("`skin golden` needs a skin file"))?;
    if write.is_none() && check.is_none() {
        return Err(String::from(
            "`skin golden` needs `--write <file>` or `--check <file>`",
        ));
    }

    let limits = Limits::default();
    let assets = load(Path::new(&file), &limits)?;
    let pictures = pictures_at(&assets, scale)?;
    let golden = render(&pictures, scale);

    if let Some(path) = write {
        std::fs::write(&path, golden.as_bytes())
            .map_err(|error| format!("cannot write `{path}`: {error}"))?;
        println!("avro-cli skin golden");
        println!("  skin: {file}");
        println!("  wrote: {path} ({} pictures at {scale}x)", pictures.len());
        return Ok(ExitCode::SUCCESS);
    }

    let path = check.expect("a mode was chosen");
    let expected =
        std::fs::read_to_string(&path).map_err(|error| format!("cannot read `{path}`: {error}"))?;
    let differences = compare(&expected, &golden);
    if differences.is_empty() {
        println!(
            "avro-cli skin golden: {file} matches {path} ({} pictures at {scale}x)",
            pictures.len()
        );
        Ok(ExitCode::SUCCESS)
    } else {
        println!("avro-cli skin golden: {file} does not match {path}");
        for difference in &differences {
            println!("  {difference}");
        }
        Ok(ExitCode::from(2))
    }
}

/// The golden text: one line per picture, canonical order.
///
/// `id<TAB>state<TAB>label<TAB>w<TAB>h<TAB>scale<TAB>fingerprint`. The label is
/// `-` when the picture has none, so the columns never shift.
#[must_use]
pub(super) fn render(pictures: &[Picture], scale: u32) -> String {
    let mut out = String::new();
    let _ = std::fmt::Write::write_fmt(
        &mut out,
        format_args!("# avro-cli skin golden — one line per picture at {scale}x\n"),
    );
    for picture in pictures {
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{:016x}\n",
                picture.id,
                picture.state.as_str(),
                picture.label.as_deref().unwrap_or("-"),
                picture.image.width,
                picture.image.height,
                scale,
                fingerprint(&picture.image),
            ),
        );
    }
    out
}

/// Every line that differs, as a sentence a person can act on.
fn compare(expected: &str, actual: &str) -> Vec<String> {
    let mut differences = Vec::new();
    for (index, (want, have)) in expected
        .lines()
        .filter(|line| !line.starts_with('#'))
        .zip(actual.lines().filter(|line| !line.starts_with('#')))
        .enumerate()
    {
        if want != have {
            differences.push(format!(
                "line {}: expected `{want}`, got `{have}`",
                index + 1
            ));
        }
    }
    let want_lines = expected
        .lines()
        .filter(|line| !line.starts_with('#'))
        .count();
    let have_lines = actual.lines().filter(|line| !line.starts_with('#')).count();
    if want_lines != have_lines {
        differences.push(format!(
            "the golden has {want_lines} pictures, this skin has {have_lines}",
        ));
    }
    differences
}
