//! `avro-cli` — corpus validator and runner now; converter and layout import
//! later (plan §7.4).

mod corpus;
mod oracle;

use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "\
avro-cli — Avro engine tooling

USAGE:
    avro-cli --version
    avro-cli corpus validate <path>...
    avro-cli corpus run <path>... [--report-only] [--engine rust] [--compare rust]
    avro-cli oracle import <keys.tsv> <edits.tsv> --layout <id> --style <modern|old> [--mode <unicode|ansi>] --out <file>

ARGS:
    <path>            a corpus file, or a directory of *.jsonl files

OPTIONS:
    --report-only     report mismatches but exit 0
    --engine rust     the only engine that exists
    --compare delphi  needs at least one `\"source\": \"delphi\"` case

  `oracle import` transcribes a capture from oracle/AvroOracle.exe into corpus
  lines labelled \"source\": \"delphi\"; see oracle/README.md.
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
        "validate" => validate(&paths),
        "run" => run_corpus(&paths, report_only, compare.as_deref()),
        other => Err(format!("unknown corpus verb `{other}`")),
    }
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
) -> Result<ExitCode, String> {
    let corpus = corpus::load_many(paths)?;
    if compare == Some("delphi") && corpus.counts().delphi == 0 {
        return Err(
            "comparing against `delphi` needs at least one corpus case with \
             `\"source\": \"delphi\"`; none were loaded (docs/DECISIONS.md R-D5)"
                .to_owned(),
        );
    }
    let report = corpus::run(&corpus);

    println!("avro-cli corpus run (engine: rust)");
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
