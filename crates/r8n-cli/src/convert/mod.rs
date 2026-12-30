//! `r8n convert`: benchmark tool output → result file.
//!
//! The rule every adapter follows: **one sample is one independent
//! execution**. The statistical test assumes independence, and timings taken
//! back to back inside one process do not have it: they share a memory
//! layout, a cache state and a moment in time. Handing them over as samples
//! makes unchanged code "significantly" different. So a tool that repeats
//! inside a process gives one sample per invocation, and more samples come
//! from converting several invocations together.

mod criterion;
mod env;
mod hyperfine;
mod pytest_benchmark;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::ValueEnum;
use r8n_core::{Direction, Measurement, MetricKey, Policy, Run, SUPPORTED_SCHEMA_VERSION};

use crate::{EXIT_INPUT_ERROR, display_name, plural};

#[derive(clap::Args)]
pub struct Args {
    /// The tool that wrote the inputs
    #[arg(long, value_enum, value_name = "TOOL")]
    from: Tool,
    /// What the tool wrote, once per independent run: JSON files (hyperfine,
    /// pytest-benchmark; `-` reads standard input) or CRITERION_HOME directories
    #[arg(required = true, value_name = "INPUT")]
    inputs: Vec<PathBuf>,
    /// Result file to write [default: standard output]
    #[arg(short, long, value_name = "FILE")]
    output: Option<PathBuf>,
    /// Revision that was measured, e.g. "$(git rev-parse --short HEAD)"
    #[arg(long, value_name = "REV")]
    revision: Option<String>,
    /// Branch that was measured
    #[arg(long)]
    branch: Option<String>,
    /// Record the os, arch, cpu and cpu_count of this machine. Use it where the benchmark ran
    #[arg(long)]
    detect_env: bool,
    /// Record one fact about the environment; wins over detected and recorded ones
    #[arg(long = "env", value_name = "KEY=VALUE", value_parser = parse_env)]
    env: Vec<(String, String)>,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Tool {
    /// hyperfine --export-json, 1.x and 2.x
    Hyperfine,
    /// Criterion.rs output directory (target/criterion), 0.3 to 0.8
    Criterion,
    /// pytest-benchmark --benchmark-json, 3.4 to 5.x
    PytestBenchmark,
}

/// What an adapter reads from one input. Every metric is a time, so lower is
/// better.
#[derive(Default)]
struct Input {
    /// Seconds or nanoseconds, whichever the tool uses.
    unit: &'static str,
    /// (benchmark, samples), in file order.
    benchmarks: Vec<(String, Vec<f64>)>,
    /// Facts the tool itself recorded where it ran.
    environment: BTreeMap<String, String>,
    revision: Option<String>,
    branch: Option<String>,
    timestamp: Option<String>,
    warnings: Vec<String>,
    /// The raw text, to notice the same run given twice.
    raw: String,
}

pub fn run(args: &Args) -> ExitCode {
    match convert(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(EXIT_INPUT_ERROR)
        }
    }
}

fn convert(args: &Args) -> Result<(), String> {
    let mut inputs = Vec::new();
    for path in &args.inputs {
        let name = display_name(path);
        let input = read(args.from, path).map_err(|e| format!("{name}: {e}"))?;
        for w in &input.warnings {
            eprintln!("warning: {name}: {w}");
        }
        inputs.push((name, input));
    }
    reject_repeated_inputs(&inputs)?;

    let mut environment = recorded_environment(&inputs, &args.env)?;
    if args.detect_env {
        env::add_detected(&mut environment, &args.env)?;
    }
    environment.extend(args.env.iter().cloned());

    let run = Run {
        schema_version: SUPPORTED_SCHEMA_VERSION,
        revision: match &args.revision {
            Some(r) => Some(r.clone()),
            None => recorded_revision(&inputs)?,
        },
        branch: args.branch.clone().or_else(|| {
            let first = inputs[0].1.branch.clone();
            first.filter(|b| inputs.iter().all(|(_, i)| i.branch.as_ref() == Some(b)))
        }),
        timestamp: inputs[0].1.timestamp.clone(),
        environment,
        measurements: merge(args.from, &inputs)?,
    };

    let mut text = serde_json::to_string_pretty(&run).map_err(|e| e.to_string())?;
    text.push('\n');
    // Whatever a tool wrote, never emit a file that r8n would then refuse.
    match r8n_core::parse_run(&text) {
        Ok(parsed) if parsed.warnings.is_empty() => {}
        Ok(parsed) => return Err(format!("cannot convert: {}", parsed.warnings[0])),
        Err(e) => return Err(format!("cannot convert: {e}")),
    }
    match &args.output {
        Some(path) => std::fs::write(path, text)
            .map_err(|e| format!("{}: cannot write: {e}", display_name(path)))?,
        None => match io::stdout().lock().write_all(text.as_bytes()) {
            Err(e) if e.kind() != io::ErrorKind::BrokenPipe => return Err(e.to_string()),
            _ => {}
        },
    }
    advise(args.from, &inputs, &run);
    Ok(())
}

fn read(tool: Tool, path: &Path) -> Result<Input, String> {
    if tool == Tool::Criterion {
        return criterion::read(path);
    }
    let text = crate::read_input(path).map_err(|e| format!("cannot read: {e}"))?;
    let mut input = match tool {
        Tool::Hyperfine => hyperfine::parse(&text)?,
        _ => pytest_benchmark::parse(&text)?,
    };
    input.raw = text;
    Ok(input)
}

/// The same measurements twice are not twice the evidence.
fn reject_repeated_inputs(inputs: &[(String, Input)]) -> Result<(), String> {
    let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
    for (name, input) in inputs {
        if let Some(first) = seen.insert(&input.raw, name) {
            return Err(format!(
                "{first} and {name} hold the same measurements; each input must be a run of its own"
            ));
        }
    }
    Ok(())
}

/// One result file describes one environment, so all inputs must agree.
/// Keys the user states with `--env` are not checked.
fn recorded_environment(
    inputs: &[(String, Input)],
    stated: &[(String, String)],
) -> Result<BTreeMap<String, String>, String> {
    let mut all: BTreeMap<String, String> = BTreeMap::new();
    for (name, input) in inputs {
        for (key, value) in &input.environment {
            let known = all.entry(key.clone()).or_insert_with(|| value.clone());
            if known != value && !stated.iter().any(|(k, _)| k == key) {
                return Err(format!(
                    "the inputs come from different environments: {key} is \"{known}\", but \"{value}\" in {name}"
                ));
            }
        }
    }
    Ok(all)
}

fn recorded_revision(inputs: &[(String, Input)]) -> Result<Option<String>, String> {
    let revisions: BTreeSet<&String> = inputs
        .iter()
        .filter_map(|(_, i)| i.revision.as_ref())
        .collect();
    if revisions.len() > 1 {
        let list: Vec<&str> = revisions.iter().map(|s| s.as_str()).collect();
        return Err(format!(
            "the inputs measured different revisions: {}; convert each one on its own",
            list.join(", ")
        ));
    }
    Ok(revisions.into_iter().next().cloned())
}

/// Append the samples of each benchmark in input order.
fn merge(tool: Tool, inputs: &[(String, Input)]) -> Result<Vec<Measurement>, String> {
    let mut measurements: Vec<Measurement> = Vec::new();
    for (name, input) in inputs {
        let mut here = BTreeSet::new();
        for (benchmark, samples) in &input.benchmarks {
            if !here.insert(benchmark) {
                let hint = match tool {
                    Tool::Hyperfine => "; give each its own name, e.g. -n 'sort {size}'",
                    _ => "",
                };
                return Err(format!(
                    "{name}: two benchmarks are called \"{benchmark}\"{hint}"
                ));
            }
            match measurements
                .iter_mut()
                .find(|m| m.key.benchmark == *benchmark)
            {
                Some(m) => m.samples.extend(samples),
                None => measurements.push(Measurement {
                    key: MetricKey {
                        benchmark: benchmark.clone(),
                        metric: "duration".into(),
                    },
                    unit: input.unit.into(),
                    direction: Some(Direction::LowerIsBetter),
                    samples: samples.clone(),
                }),
            }
        }
    }
    Ok(measurements)
}

/// Say on stderr what the samples are, and when there are too few.
fn advise(tool: Tool, inputs: &[(String, Input)], run: &Run) {
    for m in &run.measurements {
        let name = &m.key.benchmark;
        let present = inputs
            .iter()
            .filter(|(_, i)| i.benchmarks.iter().any(|(b, _)| b == name))
            .count();
        if present < inputs.len() {
            eprintln!(
                "warning: \"{name}\" is in only {present} of {} inputs",
                inputs.len()
            );
        }
    }
    let count = |m: &Measurement| m.samples.len();
    let fewest = run.measurements.iter().map(count).min().unwrap_or(0);
    let most = run.measurements.iter().map(count).max().unwrap_or(0);
    let range = if fewest == most {
        format!("{most} sample{}", plural(most))
    } else {
        format!("{fewest} to {most} samples")
    };
    let n = run.measurements.len();
    eprintln!("{n} benchmark{}, {range} each", plural(n));

    let needed = Policy::default().defaults.min_samples;
    if fewest < needed {
        let how = match tool {
            Tool::Hyperfine => "measure with --runs 10 or more",
            _ => {
                "timings inside one process are not independent, so each run gives one sample; \
                 run the benchmarks 10 times or more and pass every output to one `r8n convert`"
            }
        };
        eprintln!("note: a statistical test needs at least {needed} samples: {how}");
    }
}

fn parse_env(s: &str) -> Result<(String, String), String> {
    match s.split_once('=') {
        Some((k, v)) if !k.trim().is_empty() && !v.trim().is_empty() => {
            Ok((k.trim().to_string(), env::collapse_spaces(v)))
        }
        _ => Err("expected KEY=VALUE, e.g. runner=ci-large".into()),
    }
}

/// Middle value, or the mean of the two middle ones.
fn median(values: &[f64]) -> Result<f64, String> {
    r8n_core::stats::Summary::of(values)
        .map(|s| s.median)
        .ok_or_else(|| "no usable timings".to_string())
}
