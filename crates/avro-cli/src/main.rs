//! `avro-cli` — corpus validator and runner now; converter and layout import
//! later (plan §7.4).

mod corpus;
mod oracle;
mod skin;

use std::path::Path;
use std::process::ExitCode;

use avro_core::AnsiMapping;

const USAGE: &str = "\
avro-cli — Avro engine tooling

USAGE:
    avro-cli --version
    avro-cli corpus validate <path>...
    avro-cli corpus run <path>... [--report-only] [--engine rust] [--compare rust]
                       [--ansi-mapping <file>]
    avro-cli oracle import <keys.tsv> <edits.tsv> --layout <id> --style <modern|old> [--mode <unicode|ansi>] --out <file>
    avro-cli skin pack   <design-dir> -o <file.avroskin> [--force]
    avro-cli skin check  <file.avroskin>...
    avro-cli skin diff   <a.avroskin> <b.avroskin> [--scale 1|2] [--out <dir>]
    avro-cli skin trace  <legacy.avroskin> -o <file.avroskin> [--force]
    avro-cli skin golden <file.avroskin> --write <file> | --check <file> [--scale 1|2]

ARGS:
    <path>            a corpus file, or a directory of *.jsonl files

OPTIONS:
    --report-only     report mismatches but exit 0
    --engine rust     the only engine that exists
    --compare delphi  needs at least one `\"source\": \"delphi\"` case
    --ansi-mapping <file>
                      type with a shipped `Ansi V1` … `Ansi V7` mapping file
                      instead of the built-in table (docs/DECISIONS.md R-D21)

  `oracle import` transcribes a capture from oracle/AvroOracle.exe into corpus
  lines labelled \"source\": \"delphi\"; see oracle/README.md.

  `skin` works on the `.avroskin` formats in docs/SKIN_FORMAT.md: `pack` builds
  a vector skin from a design directory, `check` validates and rasterises one,
  `diff` compares two skins picture by picture, and `trace` rewrites a legacy v5
  skin as an exactly-equivalent vector one.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    match args.first().map(String::as_str) {
        Some("--version" | "-V") => {
            println!("avro-cli {}", env!("CARGO_PKG_VERSION"));
            Ok(ExitCode::SUCCESS)
        }
        Some("--help" | "-h") => {
            print!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        Some("corpus") => corpus_command(&args[1..]),
        Some("oracle") => oracle_command(&args[1..]),
        Some("skin") => skin::command(&args[1..], USAGE),
        Some(other) => Err(format!("unknown command `{other}`\n\n{USAGE}")),
        None => Err(format!("missing command\n\n{USAGE}")),
    }
}

fn corpus_command(args: &[String]) -> Result<ExitCode, String> {
    let Some((verb, rest)) = args.split_first() else {
        return Err(format!("missing corpus verb\n\n{USAGE}"));
    };

    let mut paths: Vec<String> = Vec::new();
    let mut report_only = false;
    let mut compare = None;
    let mut mapping_path = None;
    let mut index = 0;
    while index < rest.len() {
        let arg = rest[index].as_str();
        index += 1;
        match arg {
            "--report-only" => report_only = true,
            "--engine" => {
                let value = rest
                    .get(index)
                    .ok_or_else(|| "`--engine` needs a value".to_owned())?;
                index += 1;
                if value != "rust" {
                    return Err(format!("unknown engine `{value}`: only `rust` exists"));
                }
            }
            "--compare" => {
                let value = rest
                    .get(index)
                    .ok_or_else(|| "`--compare` needs a value".to_owned())?;
                index += 1;
                compare = Some(value.clone());
            }
            "--ansi-mapping" => {
                let value = rest
                    .get(index)
                    .ok_or_else(|| "`--ansi-mapping` needs a file".to_owned())?;
                index += 1;
                mapping_path = Some(value.clone());
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown option `{other}`"));
            }
            other => paths.push(other.to_owned()),
        }
    }

    if paths.is_empty() {
        return Err(format!("missing corpus path\n\n{USAGE}"));
    }
    if let Some(engine) = &compare {
        if engine != "rust" && engine != "delphi" {
            return Err(format!(
                "unknown comparison target `{engine}`: expected `rust` or `delphi`"
            ));
        }
    }

    match verb.as_str() {
        "validate" => {
            if mapping_path.is_some() {
                return Err(
                    "--ansi-mapping is for `corpus run`: validate reads no typing".to_owned(),
                );
            }
            validate(&paths)
        }
        "run" => {
            let mapping = match mapping_path {
                Some(path) => Some(load_mapping(&path)?),
                None => None,
            };
            run_corpus(&paths, report_only, compare.as_deref(), mapping.as_ref())
        }
        other => Err(format!("unknown corpus verb `{other}`")),
    }
}

/// Reads an `Ansi V1` … `Ansi V7` mapping file for typing (R-D21).
///
/// The file's bytes are read here, not in `avro-ansi` or `avro-core`: the
/// conversion crates take text and never touch the host.
fn load_mapping(path: &str) -> Result<AnsiMapping, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read the mapping file `{path}`: {error}"))?;
    let mapping = avro_core::ansi::mapping::Mapping::from_json(&text)
        .map_err(|error| format!("{path}: {error}"))?;
    Ok(AnsiMapping::new(mapping))
}

fn oracle_command(args: &[String]) -> Result<ExitCode, String> {
    let Some((verb, rest)) = args.split_first() else {
        return Err(format!("missing oracle verb\n\n{USAGE}"));
    };

    match verb.as_str() {
        "import" => oracle_import(rest),
        other => Err(format!("unknown oracle verb `{other}`")),
    }
}

fn oracle_import(args: &[String]) -> Result<ExitCode, String> {
    let mut positional: Vec<String> = Vec::new();
    let mut layout = None;
    let mut style = None;
    let mut mode = None;
    let mut out = None;
    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        index += 1;
        match arg {
            "--layout" | "--style" | "--mode" | "--out" => {
                let value = args
                    .get(index)
                    .ok_or_else(|| format!("`{arg}` needs a value"))?;
                index += 1;
                match arg {
                    "--layout" => layout = Some(value.clone()),
                    "--style" => style = Some(value.clone()),
                    "--mode" => mode = Some(value.clone()),
                    _ => out = Some(value.clone()),
                }
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown option `{other}`"));
            }
            other => positional.push(other.to_owned()),
        }
    }

    let [keys, edits] = positional.as_slice() else {
        return Err(format!(
            "`oracle import` needs a keys file and an edits file\n\n{USAGE}"
        ));
    };
    let layout = layout.ok_or_else(|| "`--layout` is required".to_owned())?;
    let style = style.ok_or_else(|| "`--style` is required".to_owned())?;
    let out = out.ok_or_else(|| "`--out` is required".to_owned())?;

    let imported = oracle::import_with_mode(
        Path::new(keys),
        Path::new(edits),
        &layout,
        &style,
        mode.as_deref().unwrap_or("unicode"),
        Path::new(&out),
    )?;

    println!("avro-cli oracle import");
    println!("  cases: {}", imported.cases);
    println!("  wrote: {}", imported.path.display());
    Ok(ExitCode::SUCCESS)
}

fn validate(paths: &[String]) -> Result<ExitCode, String> {
    let corpus = corpus::load_many(paths)?;
    let counts = corpus.counts();

    println!("avro-cli corpus validate");
    println!("  files: {}", corpus.files().len());
    println!(
        "  cases: {} (hand {}, delphi {}, unlabelled {})",
        counts.cases, counts.hand, counts.delphi, counts.unlabelled
    );

    let problems = corpus::validate(&corpus);
    if problems.is_empty() {
        println!("  ok");
        Ok(ExitCode::SUCCESS)
    } else {
        for problem in &problems {
            eprintln!("  invalid: {problem}");
        }
        eprintln!("  {} problem(s)", problems.len());
        Ok(ExitCode::from(2))
    }
}

fn run_corpus(
    paths: &[String],
    report_only: bool,
    compare: Option<&str>,
    mapping: Option<&AnsiMapping>,
) -> Result<ExitCode, String> {
    let corpus = corpus::load_many(paths)?;
    if compare == Some("delphi") && corpus.counts().delphi == 0 {
        return Err(
            "comparing against `delphi` needs at least one corpus case with \
             `\"source\": \"delphi\"`; none were loaded (docs/DECISIONS.md R-D5)"
                .to_owned(),
        );
    }
    let report = match mapping {
        Some(mapping) => corpus::run_with_ansi_mapping(&corpus, mapping),
        None => corpus::run(&corpus),
    };

    match mapping {
        Some(mapping) => println!(
            "avro-cli corpus run (engine: rust, ansi mapping: {})",
            mapping.mapping().encoding
        ),
        None => println!("avro-cli corpus run (engine: rust)"),
    }
    println!(
        "  cases: {}  matched: {}  mismatched: {}",
        report.total,
        report.matched,
        report.mismatches.len()
    );
    for mismatch in report.mismatches.iter().take(5) {
        println!("    {}: {}", mismatch.id, mismatch.detail);
    }
    if report.mismatches.len() > 5 {
        println!("    ... and {} more", report.mismatches.len() - 5);
    }

    if report.mismatches.is_empty() {
        Ok(ExitCode::SUCCESS)
    } else if report_only {
        println!("  report-only: a mismatch does not fail this run");
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::FAILURE)
    }
}
