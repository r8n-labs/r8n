//! Criterion.rs output directories (`target/criterion` or `$CRITERION_HOME`).
//!
//! `<benchmark>/new/sample.json` holds the latest run: `times[i]` is the total
//! time of `iters[i]` iterations, in nanoseconds. All of it happens inside one
//! process, back to back, and with the default linear sampling the entries do
//! not even have the same number of iterations. They are not independent
//! samples, so one directory gives one: the median time per iteration, the
//! same number Criterion stores in `estimates.json`.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::{Input, median};

#[derive(Deserialize)]
struct Benchmark {
    /// The id as written in the code. The directory name is not used: there,
    /// characters are replaced and long names are cut.
    full_id: String,
}

#[derive(Deserialize)]
struct Sample {
    iters: Vec<f64>,
    times: Vec<f64>,
}

pub fn read(dir: &Path) -> Result<Input, String> {
    if !dir.is_dir() {
        return Err("expected a Criterion output directory such as target/criterion".into());
    }
    let mut found = Vec::new();
    find(dir, &mut found).map_err(|e| format!("cannot read: {e}"))?;
    found.sort();
    if found.is_empty() {
        return Err("no Criterion results (<benchmark>/new/sample.json) in this directory".into());
    }
    let mut input = Input {
        unit: "ns",
        ..Input::default()
    };
    for new in found {
        let benchmark: Benchmark = load(&new.join("benchmark.json"), &mut input.raw)?;
        let sample: Sample = load(&new.join("sample.json"), &mut input.raw)?;
        let name = benchmark.full_id;
        if sample.iters.len() != sample.times.len() || sample.iters.iter().any(|i| *i <= 0.0) {
            return Err(format!("\"{name}\" has an inconsistent sample.json"));
        }
        let per_iteration: Vec<f64> = sample
            .times
            .iter()
            .zip(&sample.iters)
            .map(|(time, iters)| time / iters)
            .collect();
        let value = median(&per_iteration).map_err(|e| format!("\"{name}\": {e}"))?;
        input.benchmarks.push((name, vec![value]));
    }
    Ok(input)
}

/// Collect the `new` directories that hold a run.
fn find(dir: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let path = entry.path();
        if entry.file_name() == "new" && path.join("sample.json").is_file() {
            found.push(path);
        } else {
            find(&path, found)?;
        }
    }
    Ok(())
}

fn load<T: DeserializeOwned>(path: &Path, raw: &mut String) -> Result<T, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("{}: cannot read: {e}", path.display()))?;
    let value = serde_json::from_str(&text)
        .map_err(|e| format!("{}: not a Criterion file: {e}", path.display()))?;
    raw.push_str(&text);
    Ok(value)
}
