//! `hyperfine --export-json`. Every timing is a separate process execution,
//! so each one is a sample. Runs of one invocation still share a moment in
//! time; alternating baseline and current, and passing all the files to one
//! `convert`, takes care of that (see examples/ci/compare-refs.sh).
//!
//! Two formats exist. 1.x has no version field: `results[].times[]`, and
//! `command` holds the `-n` name if there was one. 2.x has `schema_version: 2`:
//! `results[].measurements[].time_wall_clock.value`, with `name` separate.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{Input, env};

#[derive(Deserialize)]
struct Probe {
    schema_version: Option<u64>,
}

#[derive(Deserialize)]
struct V1 {
    results: Vec<V1Result>,
}

#[derive(Deserialize)]
struct V1Result {
    command: String,
    times: Option<Vec<f64>>,
    /// Since 1.12; null for a run killed by a signal on some platforms.
    #[serde(default)]
    exit_codes: Vec<Option<i32>>,
}

#[derive(Deserialize)]
struct V2 {
    metadata: Option<V2Metadata>,
    results: Vec<V2Result>,
}

#[derive(Deserialize)]
struct V2Metadata {
    hyperfine_version: Option<String>,
    start_time: Option<String>,
    platform: Option<V2Platform>,
}

#[derive(Deserialize)]
struct V2Platform {
    os: Option<String>,
    architecture: Option<String>,
}

#[derive(Deserialize)]
struct V2Result {
    command: String,
    name: Option<String>,
    measurements: Vec<V2Measurement>,
}

#[derive(Deserialize)]
struct V2Measurement {
    time_wall_clock: V2Value,
    exit_code: Option<i32>,
}

#[derive(Deserialize)]
struct V2Value {
    value: f64,
    unit: Option<String>,
}

pub fn parse(text: &str) -> Result<Input, String> {
    let bad = |e: serde_json::Error| format!("not a hyperfine --export-json file: {e}");
    let probe: Probe = serde_json::from_str(text).map_err(bad)?;
    match probe.schema_version {
        None => v1(serde_json::from_str(text).map_err(bad)?),
        Some(2) => v2(serde_json::from_str(text).map_err(bad)?),
        Some(v) => Err(format!(
            "hyperfine JSON schema version {v} is not supported; this r8n reads 1.x output and version 2"
        )),
    }
}

fn v1(file: V1) -> Result<Input, String> {
    let mut input = Input {
        unit: "s",
        ..Input::default()
    };
    for r in file.results {
        let times = r
            .times
            .filter(|t| !t.is_empty())
            .ok_or_else(|| format!("\"{}\" has no individual times", r.command))?;
        input.warnings.extend(failures(&r.command, &r.exit_codes));
        input.benchmarks.push((r.command, times));
    }
    Ok(input)
}

fn v2(file: V2) -> Result<Input, String> {
    let mut input = Input {
        unit: "s",
        ..Input::default()
    };
    for r in file.results {
        let name = r.name.unwrap_or(r.command);
        let mut times = Vec::new();
        let mut codes = Vec::new();
        for m in r.measurements {
            if let Some(unit) = m.time_wall_clock.unit.filter(|u| u != "second") {
                return Err(format!("\"{name}\" is in {unit}, expected second"));
            }
            times.push(m.time_wall_clock.value);
            codes.push(m.exit_code);
        }
        if times.is_empty() {
            return Err(format!("\"{name}\" has no measurements"));
        }
        input.warnings.extend(failures(&name, &codes));
        input.benchmarks.push((name, times));
    }
    if let Some(m) = file.metadata {
        input.timestamp = m.start_time;
        let mut facts = BTreeMap::new();
        if let Some(v) = m.hyperfine_version {
            facts.insert("hyperfine".to_string(), v);
        }
        if let Some(p) = m.platform {
            facts.extend(p.os.map(|os| ("os".to_string(), env::normal_os(&os))));
            facts.extend(
                p.architecture
                    .map(|a| ("arch".to_string(), env::normal_arch(&a))),
            );
        }
        input.environment = facts;
    }
    Ok(input)
}

/// hyperfine stops at a failing command unless told to ignore it, so this was
/// allowed, but a command that failed may not have done its work.
fn failures(name: &str, codes: &[Option<i32>]) -> Option<String> {
    let failed = codes.iter().filter(|c| **c != Some(0)).count();
    (failed > 0).then(|| {
        format!(
            "\"{name}\": {failed} of {} runs did not exit with 0; are these times meaningful?",
            codes.len()
        )
    })
}
