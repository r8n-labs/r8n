//! `pytest --benchmark-json` (and the files `--benchmark-save` stores, which
//! differ only in leaving out the individual timings).
//!
//! `stats.data` can hold tens of thousands of rounds, all from one Python
//! process. As with Criterion, one file gives one sample: `stats.median`,
//! already in seconds per call.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{Input, env};

#[derive(Deserialize)]
struct File {
    benchmarks: Vec<Benchmark>,
    machine_info: MachineInfo,
    commit_info: Option<CommitInfo>,
    datetime: Option<String>,
    version: Option<String>,
}

#[derive(Deserialize)]
struct Benchmark {
    /// The pytest node id: path relative to the rootdir, class, function and
    /// parameter ids.
    fullname: String,
    stats: Stats,
}

#[derive(Deserialize)]
struct Stats {
    median: f64,
}

#[derive(Deserialize)]
struct MachineInfo {
    system: Option<String>,
    machine: Option<String>,
    python_version: Option<String>,
    #[serde(default)]
    cpu: Cpu,
}

#[derive(Default, Deserialize)]
struct Cpu {
    brand_raw: Option<String>,
}

#[derive(Deserialize)]
struct CommitInfo {
    id: Option<String>,
    branch: Option<String>,
    #[serde(default)]
    dirty: bool,
}

pub fn parse(text: &str) -> Result<Input, String> {
    let file: File =
        serde_json::from_str(text).map_err(|e| format!("not a pytest-benchmark JSON file: {e}"))?;

    let mut environment = BTreeMap::new();
    let mut fact = |key: &str, value: Option<String>| {
        if let Some(v) = value.filter(|v| !v.trim().is_empty()) {
            environment.insert(key.to_string(), v);
        }
    };
    let info = file.machine_info;
    let os = info.system.map(|s| env::normal_os(&s));
    let arch = info.machine.map(|s| env::normal_arch(&s));
    let cpu = info.cpu.brand_raw.filter(|_| {
        env::brand_names_the_cpu(os.as_deref().unwrap_or(""), arch.as_deref().unwrap_or(""))
    });
    fact("cpu", cpu.map(|c| env::collapse_spaces(&c)));
    fact("os", os);
    fact("arch", arch);
    fact("python", info.python_version);
    fact("pytest_benchmark", file.version);

    // Placeholders pytest-benchmark writes outside a repository.
    let commit = file.commit_info;
    let revision = commit.as_ref().and_then(|c| {
        let id = c.id.as_deref().filter(|id| *id != "unversioned")?;
        Some(format!("{id}{}", if c.dirty { "-dirty" } else { "" }))
    });
    let branch = commit
        .and_then(|c| c.branch)
        .filter(|b| !b.starts_with('('));

    Ok(Input {
        unit: "s",
        benchmarks: file
            .benchmarks
            .into_iter()
            .map(|b| (b.fullname, vec![b.stats.median]))
            .collect(),
        environment,
        revision,
        branch,
        timestamp: file.datetime.map(|t| as_utc(&t)),
        ..Input::default()
    })
}

/// Before 5.x the time is UTC but does not say so.
fn as_utc(time: &str) -> String {
    let clock = time.split_once('T').map_or("", |(_, clock)| clock);
    if clock.is_empty() || clock.contains(['Z', '+', '-']) {
        time.to_string()
    } else {
        format!("{time}Z")
    }
}

#[cfg(test)]
mod tests {
    use super::as_utc;

    #[test]
    fn timestamps_get_an_offset_once() {
        let bare = "2026-12-22T07:24:01.180273";
        assert_eq!(as_utc(bare), format!("{bare}Z"));
        let full = "2026-12-22T07:24:01.069960+00:00";
        assert_eq!(as_utc(full), full);
    }
}
