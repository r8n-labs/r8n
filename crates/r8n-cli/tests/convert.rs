//! `r8n convert` on files the real tools wrote (see fixtures/README.md).

use std::path::{Path, PathBuf};

use assert_cmd::Command;
use predicates::prelude::*;
use predicates::str::contains;
use serde_json::{Value, json};

fn fixture(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(path)
}

fn r8n() -> Command {
    let mut cmd = Command::cargo_bin("r8n").unwrap();
    // Away from any r8n.toml.
    cmd.current_dir(env!("CARGO_TARGET_TMPDIR"));
    cmd
}

fn convert(tool: &str, inputs: &[&str]) -> Command {
    let mut cmd = r8n();
    cmd.args(["convert", "--from", tool]);
    cmd.args(inputs.iter().map(|i| fixture(i)));
    cmd
}

/// Convert, check the output against the published schema, and parse it.
fn converted(cmd: &mut Command) -> Value {
    let output = cmd.assert().success().get_output().stdout.clone();
    let value: Value = serde_json::from_slice(&output).unwrap();
    let schema: Value = serde_json::from_str(r8n_core::RUN_SCHEMA_V1).unwrap();
    let errors: Vec<String> = jsonschema::validator_for(&schema)
        .unwrap()
        .iter_errors(&value)
        .map(|e| e.to_string())
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    r8n()
        .args(["validate", "--strict", "-"])
        .write_stdin(output)
        .assert()
        .success();
    value
}

fn benchmarks(run: &Value) -> Vec<&str> {
    let list = run["measurements"].as_array().unwrap();
    list.iter()
        .map(|m| m["benchmark"].as_str().unwrap())
        .collect()
}

fn read(path: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(fixture(path)).unwrap()).unwrap()
}

#[test]
fn hyperfine_versions_give_the_same_names_and_every_run() {
    for version in ["1.12.0", "1.18.0", "1.20.0", "1.21.0", "2.0.0"] {
        let file = format!("hyperfine/{version}.json");
        let run = converted(&mut convert("hyperfine", &[&file]));
        assert_eq!(benchmarks(&run), ["nap", "sleep 0.02"], "{version}");
        let raw = &read(&file)["results"][0];
        let times: Vec<f64> = match raw.get("times") {
            Some(t) => serde_json::from_value(t.clone()).unwrap(),
            None => raw["measurements"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m["time_wall_clock"]["value"].as_f64().unwrap())
                .collect(),
        };
        let first = &run["measurements"][0];
        assert_eq!(first["samples"], json!(times), "{version}");
        assert_eq!(first["metric"], "duration");
        assert_eq!(first["unit"], "s");
        assert_eq!(first["direction"], "lower_is_better");
    }
}

#[test]
fn hyperfine_2_records_the_platform_in_our_spelling() {
    let run = converted(&mut convert("hyperfine", &["hyperfine/2.0.0.json"]));
    assert_eq!(
        run["environment"],
        json!({"arch": "aarch64", "hyperfine": "2.0.0", "os": "macos"})
    );
    assert_eq!(run["timestamp"], "2026-12-22T07:25:31Z");
}

#[test]
fn hyperfine_problems_are_reported() {
    convert("hyperfine", &["hyperfine/same-name-twice.json"])
        .assert()
        .code(2)
        .stdout("")
        .stderr(contains("two benchmarks are called \"nap\"").and(contains("-n 'sort {size}'")));
    for file in [
        "hyperfine/1.20.0-failing.json",
        "hyperfine/2.0.0-failing.json",
    ] {
        convert("hyperfine", &[file])
            .assert()
            .success()
            .stderr(contains("3 of 3 runs did not exit with 0"));
    }
    let refuse = |input: &str, message: &str| {
        r8n()
            .args(["convert", "--from", "hyperfine", "-"])
            .write_stdin(input)
            .assert()
            .code(2)
            .stdout("")
            .stderr(contains(message));
    };
    refuse(
        r#"{"schema_version": 3, "results": []}"#,
        "version 3 is not supported",
    );
    refuse(r#"{"results": []}"#, "measurements");
    refuse(
        r#"{"results": [{"command": "x", "times": null}]}"#,
        "no individual times",
    );
    refuse(
        r#"{"benchmarks": []}"#,
        "not a hyperfine --export-json file",
    );
    refuse("{", "not a hyperfine --export-json file");
}

#[test]
fn criterion_gives_one_sample_per_directory() {
    for version in ["0.3.6", "0.5.1", "0.8.2"] {
        let dir = format!("criterion/{version}");
        let run = converted(&mut convert("criterion", &[&dir]));
        // Ids as in the code, not as in the directory names.
        assert_eq!(
            benchmarks(&run),
            ["fib 15", "parser/x: y?/fib/10", "parser/x: y?/fib/18"],
            "{version}"
        );
        let paths = ["fib 15", "parser_x_ y_/fib/10", "parser_x_ y_/fib/18"];
        for (m, path) in run["measurements"].as_array().unwrap().iter().zip(paths) {
            assert_eq!(m["unit"], "ns");
            let samples = m["samples"].as_array().unwrap();
            assert_eq!(samples.len(), 1);
            // Criterion's own median of the same data.
            let own = read(&format!("{dir}/{path}/new/estimates.json"));
            let own = own["median"]["point_estimate"].as_f64().unwrap();
            assert!((samples[0].as_f64().unwrap() / own - 1.0).abs() < 1e-12);
        }
    }
}

#[test]
fn criterion_needs_a_directory_with_results() {
    for (input, message) in [
        (
            "hyperfine/2.0.0.json",
            "expected a Criterion output directory",
        ),
        ("hyperfine", "no Criterion results"),
    ] {
        convert("criterion", &[input])
            .assert()
            .code(2)
            .stderr(contains(message));
    }
}

#[test]
fn pytest_benchmark_gives_one_sample_per_file() {
    for version in ["3.4.1", "4.0.0", "5.3.1", "saved"] {
        let file = format!("pytest-benchmark/{version}.json");
        let run = converted(&mut convert("pytest-benchmark", &[&file]));
        assert_eq!(
            benchmarks(&run),
            [
                "test_demo.py::test_fib[n=10]",
                "test_demo.py::test_fib[a/b [x]]",
                "test_demo.py::TestGroup::test_method"
            ],
            "{version}"
        );
        let raw = read(&file);
        for (m, b) in run["measurements"]
            .as_array()
            .unwrap()
            .iter()
            .zip(raw["benchmarks"].as_array().unwrap())
        {
            assert_eq!(m["samples"], json!([b["stats"]["median"]]), "{version}");
        }
        let env = &run["environment"];
        assert_eq!(env["os"], "macos");
        assert_eq!(env["arch"], "aarch64");
        assert_eq!(env["cpu"], "Apple M1 Pro");
        assert_eq!(run["revision"], raw["commit_info"]["id"]);
        let time = run["timestamp"].as_str().unwrap();
        assert!(time.ends_with('Z') || time.ends_with("+00:00"), "{time}");
    }
}

#[test]
fn several_runs_become_several_samples() {
    let files = [
        "pytest-benchmark/5.3.1.json",
        "pytest-benchmark/5.3.1-second-run.json",
    ];
    let run = converted(&mut convert("pytest-benchmark", &files));
    let median = |f: &str| read(f)["benchmarks"][0]["stats"]["median"].clone();
    assert_eq!(
        run["measurements"][0]["samples"],
        json!([median(files[0]), median(files[1])])
    );
    convert("pytest-benchmark", &files[..1])
        .assert()
        .stderr(contains("timings inside one process are not independent"));
}

#[test]
fn the_same_run_does_not_count_twice() {
    for (tool, input) in [
        ("hyperfine", "hyperfine/1.20.0.json"),
        ("criterion", "criterion/0.8.2"),
        ("pytest-benchmark", "pytest-benchmark/5.3.1.json"),
    ] {
        convert(tool, &[input, input])
            .assert()
            .code(2)
            .stderr(contains("hold the same measurements"));
    }
}

#[test]
fn inputs_must_share_an_environment() {
    let files = ["pytest-benchmark/4.0.0.json", "pytest-benchmark/5.3.1.json"];
    convert("pytest-benchmark", &files)
        .assert()
        .code(2)
        .stderr(contains("different environments: pytest_benchmark"));
    // The user may state what is true for all of them.
    convert("pytest-benchmark", &files)
        .args(["--env", "pytest_benchmark=mixed"])
        .assert()
        .success();
}

#[test]
fn a_benchmark_missing_from_some_inputs_is_mentioned() {
    convert(
        "hyperfine",
        &["hyperfine/1.20.0.json", "hyperfine/e2e-base.json"],
    )
    .assert()
    .success()
    .stderr(contains("\"sleep 0.02\" is in only 1 of 2 inputs"));
}

#[test]
fn stated_metadata_wins() {
    let mut cmd = convert("pytest-benchmark", &["pytest-benchmark/5.3.1.json"]);
    cmd.args(["--revision", "abc", "--branch", "topic"]);
    cmd.args(["--env", "cpu=  My   CPU ", "--env", "runner=a=b"]);
    let run = converted(&mut cmd);
    assert_eq!(run["revision"], "abc");
    assert_eq!(run["branch"], "topic");
    assert_eq!(run["environment"]["cpu"], "My CPU");
    assert_eq!(run["environment"]["runner"], "a=b");

    convert("hyperfine", &["hyperfine/1.20.0.json"])
        .args(["--env", "cpu"])
        .assert()
        .code(2)
        .stderr(contains("expected KEY=VALUE"));
}

#[test]
fn detect_env_is_stable_and_strict_env_accepts_it() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let side = |file: &str, out: &str| {
        convert("hyperfine", &[file])
            .args(["--detect-env", "--env", "cpu=test", "-o"])
            .arg(dir.join(out))
            .assert()
            .success()
            .stdout("");
    };
    side("hyperfine/e2e-base.json", "detect-a.json");
    side("hyperfine/e2e-same.json", "detect-b.json");
    let run: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("detect-a.json")).unwrap()).unwrap();
    assert_eq!(run["environment"]["os"], std::env::consts::OS);
    assert_eq!(run["environment"]["arch"], std::env::consts::ARCH);
    r8n()
        .args(["compare", "--strict-env", "detect-a.json", "detect-b.json"])
        .assert()
        .success();
}

#[test]
fn detect_env_refuses_results_from_another_machine() {
    // No machine running these tests is a "plan9".
    let input = r#"{"schema_version": 2, "metadata": {"platform": {"os": "Plan9"}},
        "results": [{"command": "x", "measurements": [{"time_wall_clock": {"value": 1}}]}]}"#;
    let mut cmd = r8n();
    cmd.args(["convert", "--from", "hyperfine", "--detect-env", "-"]);
    cmd.write_stdin(input)
        .assert()
        .code(2)
        .stderr(contains("measured on os \"plan9\""));
}

#[test]
fn hyperfine_end_to_end() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let env = [
        "--env",
        "os=macos",
        "--env",
        "arch=aarch64",
        "--env",
        "cpu=M1",
    ];
    for name in ["base", "same", "slower"] {
        convert("hyperfine", &[&format!("hyperfine/e2e-{name}.json")])
            .args(env)
            .arg("-o")
            .arg(dir.join(format!("e2e-{name}.json")))
            .assert()
            .success();
    }
    r8n()
        .args(["compare", "--strict-env", "e2e-base.json", "e2e-same.json"])
        .assert()
        .success()
        .stdout(contains("PASS"));
    // 50 ms → 70 ms, and written by hyperfine 1.20 and 2.0.
    r8n()
        .args([
            "compare",
            "--strict-env",
            "e2e-base.json",
            "e2e-slower.json",
        ])
        .assert()
        .code(1)
        .stdout(
            contains("regression")
                .and(contains("nap"))
                .and(contains("FAIL")),
        );

    // Without environment facts the comparison is only a warning ...
    convert("hyperfine", &["hyperfine/e2e-slower.json"])
        .arg("-o")
        .arg(dir.join("e2e-no-env.json"))
        .assert()
        .success();
    // ... unless the user insists on knowing.
    r8n()
        .args([
            "compare",
            "--strict-env",
            "e2e-base.json",
            "e2e-no-env.json",
        ])
        .assert()
        .code(2);
}
