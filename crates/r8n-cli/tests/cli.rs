use std::path::{Path, PathBuf};

use assert_cmd::Command;
use predicates::prelude::*;
use predicates::str::contains;

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn fixture(path: &str) -> PathBuf {
    repo("crates/r8n-core/tests/fixtures").join(path)
}

fn r8n() -> Command {
    Command::cargo_bin("r8n").unwrap()
}

#[test]
fn validate_examples_pass() {
    let mut cmd = r8n();
    cmd.arg("validate");
    for name in ["basic.json", "minimal.json", "soc-timing.json"] {
        cmd.arg(repo("examples").join(name));
    }
    cmd.assert()
        .success()
        .stdout(contains("basic.json: ok (3 measurements, 16 samples)"))
        .stdout(contains("3 files: 3 passed, 0 failed"));
}

#[test]
fn validate_reports_errors_with_paths_and_exits_2() {
    r8n()
        .arg("validate")
        .arg(fixture("invalid/empty-samples.json"))
        .assert()
        .code(2)
        .stdout(contains("empty-samples.json: invalid, 1 error"))
        .stdout(contains(
            "  error: measurements[0].samples: must not be empty",
        ));
}

#[test]
fn one_bad_file_fails_the_whole_run() {
    r8n()
        .arg("validate")
        .arg(repo("examples/minimal.json"))
        .arg(fixture("invalid/syntax-error.json"))
        .assert()
        .code(2)
        .stdout(contains("minimal.json: ok"))
        .stdout(contains("syntax-error.json: invalid JSON"))
        .stdout(contains("2 files: 1 passed, 1 failed"));
}

#[test]
fn warnings_pass_unless_strict() {
    let file = fixture("valid/unknown-fields.json");
    r8n()
        .arg("validate")
        .arg(&file)
        .assert()
        .success()
        .stdout(contains("ok, 2 warnings"))
        .stdout(contains(
            "warning: measurements[0].sampels: unknown field, ignored (did you mean `samples`?)",
        ));
    r8n()
        .args(["validate", "--strict"])
        .arg(&file)
        .assert()
        .code(2)
        .stdout(contains("failed, 2 warnings (--strict)"));
}

#[test]
fn missing_file_is_an_input_error() {
    r8n()
        .args(["validate", "does-not-exist.json"])
        .assert()
        .code(2)
        .stdout(contains("does-not-exist.json: cannot read"));
}

#[test]
fn validate_reads_stdin() {
    r8n()
        .args(["validate", "-"])
        .write_stdin(r#"{"schema_version": 1, "measurements": [{"benchmark": "b", "metric": "m", "unit": "ms", "value": 1}]}"#)
        .assert()
        .success()
        .stdout(contains("<stdin>: ok (1 measurement, 1 sample)"));
}

#[test]
fn validate_requires_a_file() {
    r8n().arg("validate").assert().code(2);
}

#[test]
fn schema_report() {
    let output = r8n()
        .args(["schema", "report"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let schema: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(schema["properties"]["report_version"]["const"], 1);
}

#[test]
fn schema_prints_the_v1_schema() {
    let output = r8n()
        .arg("schema")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let schema: serde_json::Value = serde_json::from_slice(&output).expect("schema output is JSON");
    assert_eq!(
        schema["$schema"],
        "https://json-schema.org/draft/2020-12/schema"
    );
    assert_eq!(schema["properties"]["schema_version"]["const"], 1);
}

#[test]
fn version_flag() {
    r8n()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::starts_with("r8n "));
}

// ---- compare ----------------------------------------------------------------

fn compare_examples() -> Command {
    let mut cmd = r8n();
    cmd.arg("compare")
        .arg(repo("examples/compare/main.json"))
        .arg(repo("examples/compare/pr.json"));
    cmd
}

fn pr_json() -> String {
    std::fs::read_to_string(repo("examples/compare/pr.json")).unwrap()
}

#[test]
fn compare_text_reports_regressions_and_fails_the_gate() {
    compare_examples()
        .assert()
        .code(1)
        .stdout(contains("regression   parser/large_file › duration"))
        .stdout(contains("missing      legacy/xml › duration"))
        .stdout(contains(
            "7 metrics: 2 regressions, 1 improvement, 1 missing, 1 new, 2 unchanged",
        ))
        .stdout(contains(
            "FAIL  1 failing, 1 warned (low confidence)  (fail-on: regression, low-confidence: warn)",
        ));
}

#[test]
fn compare_json_follows_the_report_schema() {
    let output = compare_examples()
        .args(["--format", "json"])
        .assert()
        .code(1)
        .get_output()
        .clone();
    assert!(
        output.stderr.is_empty(),
        "nothing but the report: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();

    let schema: serde_json::Value = serde_json::from_str(r8n_core::REPORT_SCHEMA_V1).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    assert!(validator.is_valid(&report));

    let keys: Vec<String> = report["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            format!(
                "{} {}",
                r["benchmark"].as_str().unwrap(),
                r["status"].as_str().unwrap()
            )
        })
        .collect();
    assert_eq!(
        keys,
        vec![
            "alloc/small improvement",
            "app/release unchanged",
            "http/users regression",
            "legacy/xml missing",
            "parser/large_file regression",
            "parser/large_file unchanged",
            "parser/streaming new",
        ]
    );
    assert_eq!(report["gate"]["passed"], false);
    assert_eq!(report["comparability"]["status"], "same");
}

#[test]
fn gate_policy_flags_change_only_the_exit_code() {
    // parser is a tested regression and still fails; http has one sample.
    compare_examples()
        .args(["--low-confidence", "fail"])
        .assert()
        .code(1)
        .stdout(contains("FAIL  2 failing"));
    compare_examples()
        .args(["--fail-on", "never"])
        .assert()
        .success();
}

#[test]
fn threshold_flag() {
    // Every change in the examples is under 8%.
    compare_examples()
        .args(["--threshold", "8%"])
        .assert()
        .success();
    compare_examples()
        .args(["--threshold", "5"])
        .assert()
        .code(2)
        .stderr(contains("ambiguous"));
    compare_examples()
        .args(["--min-samples", "1"])
        .assert()
        .code(2);
}

#[test]
fn alpha_flag_and_p_value() {
    compare_examples()
        .assert()
        .stdout(contains("high  0.0079"))
        .stdout(contains("high  1.1e-5  FAIL"));
    // 5 against 5 samples cannot reach p < 0.001; 10 against 10 can.
    compare_examples()
        .args(["--alpha", "0.001"])
        .assert()
        .code(1)
        .stdout(contains("too few for p < 0.001 to be possible"))
        .stdout(contains("high  1.1e-5  FAIL"));
    compare_examples()
        .args(["--alpha", "5%"])
        .assert()
        .code(2)
        .stderr(contains("between 0 and 1"));
}

#[test]
fn different_environment_is_flagged_and_strict_env_refuses_it() {
    let other_cpu = pr_json().replace("AMD EPYC 7763", "Intel Xeon 8370C");
    r8n()
        .arg("compare")
        .arg(repo("examples/compare/main.json"))
        .arg("-")
        .write_stdin(other_cpu.clone())
        .assert()
        .success() // every regression is low confidence, which only warns
        .stdout(contains("PASS  2 warned (low confidence)"))
        .stdout(contains("!! RUNS ARE NOT COMPARABLE"))
        .stdout(contains("cpu: \"AMD EPYC 7763\" -> \"Intel Xeon 8370C\""));
    r8n()
        .args(["compare", "--strict-env"])
        .arg(repo("examples/compare/main.json"))
        .arg("-")
        .write_stdin(other_cpu)
        .assert()
        .code(2)
        .stdout("")
        .stderr(contains(
            "cpu: \"AMD EPYC 7763\" (baseline) vs \"Intel Xeon 8370C\" (current)",
        ));
}

#[test]
fn strict_env_also_refuses_unrecorded_environment() {
    let no_cpu = pr_json().replace(r#", "cpu": "AMD EPYC 7763""#, "");
    assert_ne!(no_cpu, pr_json());
    r8n()
        .arg("compare")
        .arg(repo("examples/compare/main.json"))
        .arg("-")
        .write_stdin(no_cpu.clone())
        .assert()
        .code(1)
        .stdout(contains(
            "note: environment not recorded on both sides for: cpu",
        ));
    r8n()
        .args(["compare", "--strict-env"])
        .arg(repo("examples/compare/main.json"))
        .arg("-")
        .write_stdin(no_cpu)
        .assert()
        .code(2)
        .stderr(contains("not recorded on both sides: cpu"));
    // Same environment: --strict-env lets the comparison through.
    compare_examples().arg("--strict-env").assert().code(1);
}

#[test]
fn compare_input_errors_exit_2() {
    r8n()
        .args(["compare", "-", "-"])
        .assert()
        .code(2)
        .stderr(contains("only one of BASELINE and CURRENT"));
    r8n()
        .arg("compare")
        .arg(repo("examples/compare/main.json"))
        .arg(fixture("invalid/empty-samples.json"))
        .assert()
        .code(2)
        .stdout("")
        .stderr(contains("measurements[0].samples: must not be empty"));
}

#[test]
fn input_warnings_go_to_stderr_and_do_not_stop_the_comparison() {
    let dir = workspace("input-warnings", None);
    let typo = one("a", "ms").replace("\"unit\"", "\"sampels\": [1], \"unit\"");
    std::fs::write(dir.join("typo.json"), typo).unwrap();
    r8n()
        .current_dir(&dir)
        .args(["compare", "--format", "json", "typo.json", "typo.json"])
        .assert()
        .success()
        .stderr(contains("warning:").and(contains("did you mean `samples`?")))
        .stdout(contains("\"report_version\": 1"));
}

// ---- configuration ------------------------------------------------------------

/// A directory of its own with the example results and this `r8n.toml`.
fn workspace(name: &str, config: Option<&str>) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for file in ["main.json", "pr.json"] {
        std::fs::copy(repo("examples/compare").join(file), dir.join(file)).unwrap();
    }
    if let Some(config) = config {
        std::fs::write(dir.join("r8n.toml"), config).unwrap();
    }
    dir
}

fn compare_in(dir: &Path) -> Command {
    let mut cmd = r8n();
    cmd.current_dir(dir)
        .args(["compare", "main.json", "pr.json"]);
    cmd
}

#[test]
fn single_measurement_metric_blocks_only_by_explicit_rule() {
    // +1.95%, one sample: unnoticed by default.
    compare_examples()
        .args(["--show", "all"])
        .assert()
        .stdout(contains("unchanged    app/release › size"));
    let output = compare_examples()
        .args(["--format", "json", "--config"])
        .arg(repo("examples/compare/r8n.toml"))
        .assert()
        .code(1)
        .get_output()
        .stdout
        .clone();
    let report: serde_json::Value = serde_json::from_slice(&output).unwrap();
    let results = report["results"].as_array().unwrap();
    let size = results.iter().find(|r| r["metric"] == "size").unwrap();
    assert_eq!(size["status"], "regression");
    assert_eq!(size["confidence"], "low", "the rule adds no confidence");
    assert_eq!(size["evidence"]["statistical"], "not_tested");
    let failing = report["gate"]["failing"].as_array().unwrap();
    assert!(failing.iter().any(|k| k["metric"] == "size"));
    // http/users is also low, has no rule, and only warns.
    assert_eq!(report["gate"]["warned"][0]["benchmark"], "http/users");
    assert_eq!(report["summary"]["ignored"], 1);
}

#[test]
fn config_is_found_in_the_current_directory_only() {
    let dir = workspace("config-lookup", Some("[gate]\nfail_on = \"never\"\n"));
    compare_in(&dir)
        .assert()
        .success()
        .stdout(contains("config:   r8n.toml"));
    compare_in(&dir)
        .arg("--no-config")
        .assert()
        .code(1)
        .stdout(contains("config:").not());
    let below = dir.join("below");
    std::fs::create_dir(&below).unwrap();
    r8n()
        .current_dir(&below)
        .args(["compare", "../main.json", "../pr.json"])
        .assert()
        .code(1);
    compare_in(&dir)
        .args(["--no-config", "--config", "r8n.toml"])
        .assert()
        .code(2);
}

#[test]
fn flags_beat_metric_rules_beat_defaults() {
    // parser/large_file › duration: +7.69%, high confidence.
    let dir = workspace(
        "precedence",
        Some(
            r#"
            [defaults]
            threshold = "50%"
            [[metric]]
            benchmark = "parser/*"
            threshold = "1%"
            [[metric]]
            benchmark = "*"
            metric = "duration"
            threshold = "6%"
            [[metric]]
            metric = "throughput"
            low_confidence = "fail"
            "#,
        ),
    );
    let line = |threshold: &str| {
        predicate::str::is_match(format!(
            r"parser/large_file › duration .* {threshold} +(high|-)"
        ))
        .unwrap()
    };
    // The later, broader rule wins over the earlier, narrower one.
    compare_in(&dir).assert().code(1).stdout(line("6%"));
    compare_in(&dir)
        .args(["--threshold", "7%", "--show", "all"])
        .assert()
        .code(1)
        .stdout(line("7%"));
    compare_in(&dir)
        .args(["--threshold", "8%"])
        .assert()
        .success();
    // Gate flags too: `fail` for throughput does not survive the flag.
    compare_in(&dir)
        .args(["--threshold", "6.5%"])
        .assert()
        .code(1)
        .stdout(contains("2 failing"))
        .stdout(contains("1 metric overrides this"));
    compare_in(&dir)
        .args(["--threshold", "6.5%", "--low-confidence", "warn"])
        .assert()
        .code(1)
        .stdout(contains("1 failing, 1 warned"))
        .stdout(contains("overrides").not());
}

#[test]
fn config_mistakes_exit_2() {
    let dir = workspace(
        "bad-config",
        Some("[defaults]\nthreshold = \"5%\"\nalhpa = 0.1\n"),
    );
    compare_in(&dir)
        .assert()
        .code(2)
        .stdout("")
        .stderr(contains("r8n.toml").and(contains("line 3").and(contains("alhpa"))));
    compare_in(&dir)
        .args(["--config", "missing.toml"])
        .assert()
        .code(2)
        .stderr(contains("missing.toml: cannot read"));
}

#[test]
fn unused_rules_are_reported() {
    let dir = workspace(
        "unused-rule",
        Some(
            "[[metric]]\nmetric = \"size\"\nignore = true\n[[metric]]\nbenchmark = \"parsre/*\"\n",
        ),
    );
    compare_in(&dir)
        .args(["--format", "json", "--threshold", "5%"])
        .assert()
        .code(1)
        .stderr("warning: r8n.toml: [[metric]] #2 (benchmark \"parsre/*\", metric \"*\") matches no metric\n");
}

// ---- reports for people ---------------------------------------------------------

#[test]
fn color_only_when_asked_or_on_a_terminal() {
    compare_examples().assert().stdout(contains("\u{1b}").not());
    compare_examples()
        .args(["--color", "always"])
        .assert()
        .stdout(contains("\u{1b}[31mregression\u{1b}[0m"));
}

#[test]
fn markdown_out_appends_next_to_the_main_report() {
    let dir = workspace("markdown-out", None);
    std::fs::write(dir.join("summary.md"), "earlier step\n").unwrap();
    compare_in(&dir)
        .args(["--markdown-out", "summary.md"])
        .assert()
        .code(1)
        .stdout(contains("STATUS"));
    let summary = std::fs::read_to_string(dir.join("summary.md")).unwrap();
    assert!(summary.starts_with("earlier step\n## Performance: ❌ FAIL"));
    compare_in(&dir)
        .args(["--markdown-out", "no/such/dir.md"])
        .assert()
        .code(2)
        .stderr(contains("cannot write"));
}

#[test]
fn names_cannot_smuggle_escape_sequences_or_table_cells() {
    let evil = r#"{"schema_version": 1, "measurements": [{"benchmark": "a\u001b[2J|b\n# c",
        "metric": "m", "unit": "<b>", "direction": "lower_is_better", "value": 1}]}"#;
    let dir = workspace("evil-names", None);
    std::fs::write(dir.join("evil.json"), evil).unwrap();
    std::fs::write(
        dir.join("evil2.json"),
        evil.replace("\"value\": 1", "\"value\": 2"),
    )
    .unwrap();
    let run = |format: &str| {
        let mut cmd = r8n();
        cmd.current_dir(&dir)
            .args(["compare", "evil.json", "evil2.json", "-f", format])
            .args(["--color", "always"]);
        String::from_utf8(cmd.assert().success().get_output().stdout.clone()).unwrap()
    };
    assert!(!run("text").contains("\u{1b}[2J"));
    let markdown = run("markdown");
    assert!(!markdown.contains("\n# c") && !markdown.contains("<b>"));
    let row = markdown
        .lines()
        .find(|l| l.contains("regression |"))
        .unwrap();
    assert_eq!(row.matches('|').count(), 11, "{row}");
}

#[test]
fn many_tests_are_called_out() {
    let file = |shift: f64| {
        let rows: Vec<String> = (0..40)
            .map(|i| {
                let by = if i == 0 { shift } else { 1.0 };
                let samples = [100.0, 101.0, 102.0, 103.0, 104.0].map(|x| x * by);
                format!(
                    r#"{{"benchmark": "b{i}", "metric": "m", "unit": "ms", "direction": "lower_is_better", "samples": {samples:?}}}"#
                )
            })
            .collect();
        format!(
            r#"{{"schema_version": 1, "measurements": [{}]}}"#,
            rows.join(",")
        )
    };
    let dir = workspace("many-tests", None);
    std::fs::write(dir.join("a.json"), file(1.0)).unwrap();
    std::fs::write(dir.join("b.json"), file(1.5)).unwrap();
    let hint = "40 metrics were tested and p-values are not corrected";
    r8n()
        .current_dir(&dir)
        .args(["compare", "a.json", "b.json"])
        .assert()
        .code(1)
        .stdout(contains(hint));
    // Nothing regressed, or few tests: no lecture.
    r8n()
        .current_dir(&dir)
        .args(["compare", "a.json", "a.json"])
        .assert()
        .success()
        .stdout(contains("corrected").not());
    compare_examples()
        .assert()
        .stdout(contains("corrected").not());
}

/// The complete text and Markdown reports. After an intended change:
/// `UPDATE_GOLDEN=1 cargo test -p r8n --test cli snapshots`, then review.
#[test]
fn snapshots() {
    let cases: [(&str, &str, &[&str]); 3] = [
        (
            "example",
            "examples/compare/main.json examples/compare/pr.json",
            &["--config", "examples/compare/r8n.toml", "--show", "all"],
        ),
        (
            "verdicts",
            "crates/r8n-core/tests/golden/verdicts/baseline.json crates/r8n-core/tests/golden/verdicts/current.json",
            &[],
        ),
        (
            "environment",
            "crates/r8n-core/tests/golden/environment/baseline.json crates/r8n-core/tests/golden/environment/current.json",
            &[],
        ),
    ];
    for (name, files, options) in cases {
        for (format, extension) in [("text", "txt"), ("markdown", "md")] {
            let output = r8n()
                .current_dir(repo("."))
                .arg("compare")
                .args(files.split(' '))
                .args(options)
                .args(["--format", format])
                .output()
                .unwrap();
            let actual = String::from_utf8(output.stdout)
                .unwrap()
                .replace(concat!("r8n ", env!("CARGO_PKG_VERSION")), "r8n <version>");
            let path = repo("crates/r8n-cli/tests/snapshots").join(format!("{name}.{extension}"));
            if std::env::var_os("UPDATE_GOLDEN").is_some() {
                std::fs::write(&path, actual).unwrap();
            } else {
                let expected = std::fs::read_to_string(&path).unwrap();
                assert_eq!(actual, expected, "{}", path.display());
            }
        }
    }
}

// ---- things that must not look like a pass ------------------------------------

fn one(benchmark: &str, unit: &str) -> String {
    format!(
        r#"{{"schema_version": 1, "measurements": [{{"benchmark": "{benchmark}", "metric": "duration", "unit": "{unit}", "direction": "lower_is_better", "samples": [1, 2, 3, 4, 5]}}]}}"#
    )
}

#[test]
fn comparing_nothing_is_an_error_not_a_pass() {
    let dir = workspace("nothing-compared", None);
    std::fs::write(dir.join("a.json"), one("a", "ms")).unwrap();
    std::fs::write(dir.join("renamed.json"), one("b", "ms")).unwrap();
    std::fs::write(dir.join("unit.json"), one("a", "s")).unwrap();
    let compare = |other: &str, options: &[&str]| {
        let mut cmd = r8n();
        cmd.current_dir(&dir)
            .args(["compare", "a.json", other])
            .args(options);
        cmd.assert()
    };
    compare("renamed.json", &["--format", "json"])
        .code(2)
        .stdout("")
        .stderr(contains("nothing was compared"))
        .stderr(contains("a › duration: only in the baseline"))
        .stderr(contains("b › duration: only in the current run"));
    compare("unit.json", &[])
        .code(2)
        .stderr(contains("a › duration: baseline unit \"ms\" differs"));
    // Ignoring everything is a decision, not an accident.
    std::fs::write(
        dir.join("ignore.toml"),
        "[[metric]]\nmetric = \"*\"\nignore = true\n",
    )
    .unwrap();
    compare("a.json", &["--config", "ignore.toml"]).success();
}

#[test]
fn unconverted_tool_output_points_to_convert() {
    let raw = repo("crates/r8n-cli/tests/fixtures/hyperfine/1.20.0.json");
    r8n()
        .arg("compare")
        .args([&raw, &raw])
        .assert()
        .code(2)
        .stderr(contains("convert it first: r8n convert --from TOOL"));
}

#[test]
fn byte_order_marks_are_accepted_and_utf16_is_explained() {
    let text = one("a", "ms");
    let validate = |bytes: Vec<u8>| r8n().args(["validate", "-"]).write_stdin(bytes).assert();
    validate(format!("\u{feff}{text}").into_bytes()).success();
    let utf16 = std::iter::once(0xfeff).chain(text.encode_utf16());
    validate(utf16.flat_map(u16::to_le_bytes).collect())
        .code(2)
        .stdout(contains("not UTF-8 text"));
}

#[test]
fn a_reader_that_stops_early_is_not_an_error() {
    for args in [&["schema"][..], &["schema", "report"]] {
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_r8n"))
            .args(args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }
}
