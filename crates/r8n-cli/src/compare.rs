//! `r8n compare`: load two result files, build a policy from the flags, run
//! the core comparison and turn the gate into an exit code.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anstream::{AutoStream, ColorChoice};
use clap::ValueEnum;
use r8n_core::report::{ComparabilityStatus, Status};
use r8n_core::{FailOn, LowConfidence, MetricRule, ParseError, Policy, Report, Run, parse_run};

use crate::config::{self, parse_alpha, parse_threshold};
use crate::render::{self, Context};
use crate::{EXIT_GATE_FAILED, EXIT_INPUT_ERROR, display_name, read_input};

/// Metrics named in an error message before it is cut short.
const MAX_LISTED: usize = 10;

#[derive(clap::Args)]
#[command(
    after_help = "Exit codes: 0 = the gate passed, 1 = it failed, 2 = usage or input error, nothing to compare, or refused by --strict-env"
)]
pub struct Args {
    /// Baseline result file (`-` reads standard input)
    baseline: PathBuf,
    /// Current result file (`-` reads standard input; only one side may use it)
    current: PathBuf,
    /// Configuration file [default: r8n.toml in the current directory, if there is one]
    #[arg(short, long, value_name = "FILE")]
    config: Option<PathBuf>,
    /// Do not look for r8n.toml
    #[arg(long, conflicts_with = "config")]
    no_config: bool,
    /// Relative threshold for every metric, e.g. `5%` or `0.05` [default: 5%]
    #[arg(short, long, value_name = "PCT", value_parser = parse_threshold)]
    threshold: Option<f64>,
    /// Samples needed on each side for a statistical test [default: 5]
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(2..))]
    min_samples: Option<u64>,
    /// Significance level: a tested change counts only if p is below it [default: 0.05]
    #[arg(long, value_name = "P", value_parser = parse_alpha)]
    alpha: Option<f64>,
    /// Which results fail the gate [default: regression]
    #[arg(long, value_enum, value_name = "MODE")]
    fail_on: Option<FailOnArg>,
    /// What a regression without statistical backing (too few samples, or different environments)
    /// does: fail, or only warn [default: warn]
    #[arg(long, value_enum, value_name = "POLICY")]
    low_confidence: Option<LowConfidenceArg>,
    /// Refuse to compare (exit 2) unless os, arch and cpu are recorded on both sides and equal
    #[arg(long)]
    strict_env: bool,
    /// Output format
    #[arg(short, long, value_enum, default_value_t = Format::Text)]
    format: Format,
    /// Which metrics text and Markdown list; JSON always has all of them
    #[arg(long, value_enum, default_value_t = Show::Changed)]
    show: Show,
    /// Also write a Markdown report to this file, e.g. "$GITHUB_STEP_SUMMARY" (appended)
    #[arg(long, value_name = "FILE")]
    markdown_out: Option<PathBuf>,
    /// Color the text report
    #[arg(long, value_enum, default_value_t = Color::Auto)]
    color: Color,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Show {
    /// Everything except unchanged and ignored
    Changed,
    All,
}

#[derive(Clone, Copy, ValueEnum)]
enum Color {
    Auto,
    Always,
    Never,
}

#[derive(Clone, Copy, ValueEnum)]
enum FailOnArg {
    Regression,
    Inconclusive,
    Never,
}

#[derive(Clone, Copy, ValueEnum)]
enum LowConfidenceArg {
    Fail,
    Warn,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Text,
    Markdown,
    Json,
}

pub fn run(args: &Args) -> ExitCode {
    if args.baseline == Path::new("-") && args.current == Path::new("-") {
        eprintln!("error: only one of BASELINE and CURRENT can be `-` (standard input)");
        return ExitCode::from(EXIT_INPUT_ERROR);
    }
    let (Some(baseline), Some(current)) = (load(&args.baseline), load(&args.current)) else {
        return ExitCode::from(EXIT_INPUT_ERROR);
    };

    let (mut policy, config) = match load_config(args) {
        Ok(loaded) => loaded,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(EXIT_INPUT_ERROR);
        }
    };
    let rules_in_file = policy.metrics.len();
    apply_flags(&mut policy, args);
    let report = r8n_core::compare(&baseline, &current, &policy);

    if args.strict_env && report.comparability.status != ComparabilityStatus::Same {
        let c = &report.comparability;
        eprintln!("error: --strict-env: the runs are not known to be comparable");
        for d in &c.differences {
            eprintln!(
                "  {}: \"{}\" (baseline) vs \"{}\" (current)",
                d.key, d.baseline, d.current
            );
        }
        if !c.unchecked.is_empty() {
            eprintln!("  not recorded on both sides: {}", c.unchecked.join(", "));
        }
        return ExitCode::from(EXIT_INPUT_ERROR);
    }

    if let Some(problem) = nothing_compared(&report) {
        eprintln!("error: {problem}");
        return ExitCode::from(EXIT_INPUT_ERROR);
    }

    let context = Context {
        baseline: display_name(&args.baseline),
        current: display_name(&args.current),
        config,
        show_all: args.show == Show::All,
    };
    if let Some(name) = &context.config {
        warn_unused_rules(name, &policy.metrics[..rules_in_file], &report);
    }
    if let Some(path) = &args.markdown_out
        && let Err(e) = append(path, &render::markdown::render(&report, &context))
    {
        eprintln!("error: cannot write {}: {e}", path.display());
        return ExitCode::from(EXIT_INPUT_ERROR);
    }
    if let Err(e) = print(args, &report, &context)
        && e.kind() != io::ErrorKind::BrokenPipe
    {
        eprintln!("error: cannot write the report: {e}");
        return ExitCode::from(EXIT_INPUT_ERROR);
    }

    if report.gate.passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(EXIT_GATE_FAILED)
    }
}

fn print(args: &Args, report: &Report, context: &Context) -> io::Result<()> {
    let mut out = io::stdout().lock();
    match args.format {
        Format::Json => {
            serde_json::to_writer_pretty(&mut out, report).map_err(io::Error::other)?;
            writeln!(out)
        }
        Format::Markdown => write!(out, "{}", render::markdown::render(report, context)),
        Format::Text => {
            // Auto: no color when piped or when NO_COLOR is set.
            let choice = match args.color {
                Color::Auto => ColorChoice::Auto,
                Color::Always => ColorChoice::Always,
                Color::Never => ColorChoice::Never,
            };
            let mut out = AutoStream::new(out, choice);
            write!(out, "{}", render::text::render(report, context))
        }
    }
}

/// A gate that judged nothing must not say "passed": that is what a renamed
/// benchmark or the wrong file looks like. Metrics ignored on purpose are fine.
fn nothing_compared(report: &Report) -> Option<String> {
    let s = &report.summary;
    let judged = s.regression + s.improvement + s.unchanged + s.inconclusive;
    if judged > 0 || s.missing + s.new + s.invalid == 0 {
        return None;
    }
    let mut problem = "nothing was compared: no metric could be matched and judged".to_string();
    for r in report.results.iter().take(MAX_LISTED) {
        let why = match r.status {
            Status::Missing => "only in the baseline",
            Status::New => "only in the current run",
            Status::Invalid => r.notes.first().map_or("invalid", |n| n.message.as_str()),
            _ => continue,
        };
        problem += &format!(
            "\n  {}: {}",
            render::printable(&r.key.to_string()),
            render::printable(why)
        );
    }
    if report.results.len() > MAX_LISTED {
        problem += &format!("\n  ... {} metrics in total", report.results.len());
    }
    Some(problem)
}

/// Appending is what `$GITHUB_STEP_SUMMARY` needs: earlier steps may have
/// written there.
fn append(path: &Path, text: &str) -> io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(text.as_bytes())
}

/// The policy from the configuration file, and the file's name if one was used.
fn load_config(args: &Args) -> Result<(Policy, Option<String>), String> {
    let path = match &args.config {
        Some(path) => path.as_path(),
        None if args.no_config => return Ok((Policy::default(), None)),
        None => Path::new(config::DEFAULT_FILE),
    };
    let name = path.display().to_string();
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if args.config.is_none() && e.kind() == io::ErrorKind::NotFound => {
            return Ok((Policy::default(), None));
        }
        Err(e) => return Err(format!("{name}: cannot read: {e}")),
    };
    let policy = config::parse(&text).map_err(|e| format!("{name}: {e}"))?;
    Ok((policy, Some(name)))
}

/// A rule that matches nothing is usually a typo or a renamed benchmark, and
/// would otherwise silently stop protecting it.
fn warn_unused_rules(name: &str, rules: &[MetricRule], report: &Report) {
    for (i, rule) in rules.iter().enumerate() {
        if !report.results.iter().any(|r| rule.matches(&r.key)) {
            eprintln!(
                "warning: {name}: [[metric]] #{} (benchmark \"{}\", metric \"{}\") matches no metric",
                i + 1,
                rule.benchmark,
                rule.metric
            );
        }
    }
}

/// Read and parse one result file. Problems go to stderr so that stdout
/// carries only the report.
fn load(path: &Path) -> Option<Run> {
    let name = display_name(path);
    let text = match read_input(path) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("error: {name}: cannot read: {e}");
            return None;
        }
    };
    match parse_run(&text) {
        Ok(parsed) => {
            for w in &parsed.warnings {
                eprintln!("warning: {name}: {w}");
            }
            Some(parsed.run)
        }
        Err(ParseError::Syntax(e)) => {
            eprintln!("error: {name}: invalid JSON: {e}");
            None
        }
        Err(ParseError::Invalid { errors, .. }) => {
            eprintln!("error: {name}: not a valid r8n result file (see `r8n validate`)");
            for e in &errors {
                eprintln!("  {e}");
            }
            if errors.iter().any(|e| e.path == "schema_version") {
                eprintln!(
                    "  (if a benchmark tool wrote this file, convert it first: r8n convert --from TOOL {name})"
                );
            }
            None
        }
    }
}

/// Flags beat the whole configuration file. Rules apply in order and the last
/// one wins, so the flags simply become a final rule for every metric.
fn apply_flags(policy: &mut Policy, args: &Args) {
    let fail_on = args.fail_on.map(|f| match f {
        FailOnArg::Regression => FailOn::Regression,
        FailOnArg::Inconclusive => FailOn::Inconclusive,
        FailOnArg::Never => FailOn::Never,
    });
    let low_confidence = args.low_confidence.map(|l| match l {
        LowConfidenceArg::Fail => LowConfidence::Fail,
        LowConfidenceArg::Warn => LowConfidence::Warn,
    });
    policy.metrics.push(MetricRule {
        threshold: args.threshold,
        min_samples: args
            .min_samples
            .map(|n| usize::try_from(n).unwrap_or(usize::MAX)),
        alpha: args.alpha,
        fail_on,
        low_confidence,
        ..MetricRule::default()
    });
    // The report states the general gate policy, so set that as well.
    policy.gate.fail_on = fail_on.unwrap_or(policy.gate.fail_on);
    policy.gate.low_confidence = low_confidence.unwrap_or(policy.gate.low_confidence);
}
