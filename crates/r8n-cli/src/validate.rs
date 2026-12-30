//! `r8n validate`: check result files and list every problem with its path.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use r8n_core::{Issue, ParseError, Parsed, parse_run};

use crate::{EXIT_INPUT_ERROR, display_name, plural, read_input};

pub fn run(files: &[PathBuf], strict: bool) -> ExitCode {
    let mut out = io::stdout().lock();
    let mut failed = 0;
    for path in files {
        let name = display_name(path);
        let passed = match read_input(path) {
            Err(e) => {
                let _ = writeln!(out, "{name}: cannot read: {e}");
                false
            }
            Ok(text) => report_file(&mut out, &name, parse_run(&text), strict),
        };
        if !passed {
            failed += 1;
        }
    }
    if files.len() > 1 {
        let total = files.len();
        let _ = writeln!(
            out,
            "\n{total} files: {} passed, {failed} failed",
            total - failed
        );
    }
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(EXIT_INPUT_ERROR)
    }
}

/// Print the outcome for one file; returns whether it passed.
fn report_file(
    out: &mut impl Write,
    name: &str,
    result: Result<Parsed, ParseError>,
    strict: bool,
) -> bool {
    match result {
        Ok(Parsed { run, warnings }) => {
            let samples: usize = run.measurements.iter().map(|m| m.samples.len()).sum();
            let counts = format!(
                "{} measurement{}, {samples} sample{}",
                run.measurements.len(),
                plural(run.measurements.len()),
                plural(samples)
            );
            let passed = !strict || warnings.is_empty();
            let verdict = match (warnings.len(), passed) {
                (0, _) => "ok".to_string(),
                (n, true) => format!("ok, {n} warning{}", plural(n)),
                (n, false) => format!("failed, {n} warning{} (--strict)", plural(n)),
            };
            let _ = writeln!(out, "{name}: {verdict} ({counts})");
            print_issues(out, "warning", &warnings);
            passed
        }
        Err(ParseError::Syntax(e)) => {
            let _ = writeln!(out, "{name}: invalid JSON");
            let _ = writeln!(out, "  error: {e}");
            false
        }
        Err(ParseError::Invalid { errors, warnings }) => {
            let n = errors.len();
            let _ = writeln!(out, "{name}: invalid, {n} error{}", plural(n));
            print_issues(out, "error", &errors);
            print_issues(out, "warning", &warnings);
            false
        }
    }
}

fn print_issues(out: &mut impl Write, label: &str, issues: &[Issue]) {
    for issue in issues {
        let _ = writeln!(out, "  {label}: {issue}");
    }
}
