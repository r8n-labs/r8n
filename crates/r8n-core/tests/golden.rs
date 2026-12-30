//! Golden tests of the JSON report, the contract that other programs
//! read. Each `tests/golden/<case>/` holds two result files and the report
//! they must produce. After an intended change:
//!
//!     UPDATE_GOLDEN=1 cargo test -p r8n-core --test golden
//!
//! then review the diff against the versioning rules in `src/report.rs`:
//! adding a field is compatible, anything else bumps `report_version`.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use r8n_core::{
    Direction, FailOn, LowConfidence, MetricRule, Policy, REPORT_SCHEMA_V1, Threshold, compare,
    parse_run,
};
use serde_json::Value;

fn dir(case: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(case)
}

fn read(case: &str, file: &str) -> String {
    let path = dir(case).join(file);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn check(case: &str, policy: &Policy) {
    let baseline = parse_run(&read(case, "baseline.json")).unwrap().run;
    let current = parse_run(&read(case, "current.json")).unwrap().run;
    let mut actual = serde_json::to_value(compare(&baseline, &current, policy)).unwrap();
    // The only field that changes with every release.
    assert_eq!(actual["r8n_version"], env!("CARGO_PKG_VERSION"));
    actual["r8n_version"] = "<version>".into();

    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        let text = serde_json::to_string_pretty(&actual).unwrap() + "\n";
        fs::write(dir(case).join("report.json"), text).unwrap();
        return;
    }
    let expected: Value = serde_json::from_str(&read(case, "report.json")).unwrap();
    let mut differences = Vec::new();
    diff("$", &expected, &actual, &mut differences);
    assert!(
        differences.is_empty(),
        "the report for `{case}` changed (see the top of this file):\n  {}",
        differences.join("\n  ")
    );
}

/// Every difference, by path. Numbers may differ in the last few bits, since
/// `exp` is not identical on every platform; everything else must be equal.
fn diff(path: &str, expected: &Value, actual: &Value, out: &mut Vec<String>) {
    match (expected, actual) {
        (Value::Object(e), Value::Object(a)) => {
            for key in e.keys().chain(a.keys()).collect::<BTreeSet<_>>() {
                let path = format!("{path}.{key}");
                match (e.get(key), a.get(key)) {
                    (Some(e), Some(a)) => diff(&path, e, a, out),
                    (Some(_), None) => out.push(format!("{path}: removed")),
                    _ => out.push(format!("{path}: added")),
                }
            }
        }
        (Value::Array(e), Value::Array(a)) if e.len() == a.len() => {
            for (i, (e, a)) in e.iter().zip(a).enumerate() {
                diff(&format!("{path}[{i}]"), e, a, out);
            }
        }
        (Value::Number(e), Value::Number(a)) if e.is_f64() && a.is_f64() => {
            let (e, a) = (e.as_f64().unwrap(), a.as_f64().unwrap());
            if (e - a).abs() > 1e-12 * e.abs().max(a.abs()) {
                out.push(format!("{path}: expected {e}, got {a}"));
            }
        }
        _ if expected == actual => {}
        _ => out.push(format!("{path}: expected {expected}, got {actual}")),
    }
}

/// Default policy, same environment, one entry per way a verdict can come out.
#[test]
fn verdicts() {
    check("verdicts", &Policy::default());
}

/// Different environment, absolute threshold, warn-only gate.
#[test]
fn environment() {
    let mut policy = Policy::default();
    policy.defaults.threshold = Threshold::Absolute { value: 0.05 };
    policy.gate.low_confidence = LowConfidence::Warn;
    check("environment", &policy);
}

/// Per-metric rules: gate overrides, direction, thresholds and `ignore`.
#[test]
fn rules() {
    let rule = |benchmark: &str| MetricRule {
        benchmark: benchmark.into(),
        ..MetricRule::default()
    };
    let policy = Policy {
        metrics: vec![
            MetricRule {
                threshold: Some(0.01),
                low_confidence: Some(LowConfidence::Fail),
                ..rule("binary/*")
            },
            MetricRule {
                direction: Some(Direction::HigherIsBetter),
                threshold_abs: Some(0.05),
                ..rule("synth/*")
            },
            MetricRule {
                ignore: Some(true),
                ..rule("flaky/*")
            },
            MetricRule {
                fail_on: Some(FailOn::Inconclusive),
                min_abs_change: Some(1.0),
                alpha: Some(0.01),
                ..rule("latency")
            },
        ],
        ..Policy::default()
    };
    check("rules", &policy);
}

/// The golden reports exercise the whole vocabulary of the contract, so a
/// renamed status, note code or method cannot slip through.
#[test]
fn golden_files_cover_the_contract() {
    let mut statuses = BTreeSet::new();
    let mut notes = BTreeSet::new();
    let mut methods = BTreeSet::new();
    for case in ["verdicts", "environment", "rules"] {
        let report: Value = serde_json::from_str(&read(case, "report.json")).unwrap();
        for r in report["results"].as_array().unwrap() {
            statuses.insert(r["status"].as_str().unwrap().to_string());
            if let Some(m) = r["test"]["method"].as_str() {
                methods.insert(m.to_string());
            }
            for n in r["notes"].as_array().unwrap() {
                notes.insert(n["code"].as_str().unwrap().to_string());
            }
        }
    }
    let schema: Value = serde_json::from_str(REPORT_SCHEMA_V1).unwrap();
    let result = &schema["$defs"]["result"]["properties"];

    assert_eq!(statuses, strings(&result["status"]["enum"]));
    let test = &result["test"]["oneOf"][0]["properties"];
    assert_eq!(methods, strings(&test["method"]["enum"]));

    // `no_samples` cannot come from a parsed file.
    notes.insert("no_samples".to_string());
    let documented = result["notes"]["items"]["properties"]["code"]["description"]
        .as_str()
        .unwrap();
    let documented: BTreeSet<String> = documented
        .strip_prefix("Known codes: ")
        .and_then(|d| d.split_once('.'))
        .unwrap()
        .0
        .split(", ")
        .map(String::from)
        .collect();
    assert_eq!(notes, documented);
}

fn strings(array: &Value) -> BTreeSet<String> {
    let items = array.as_array().unwrap().iter();
    items.map(|v| v.as_str().unwrap().to_string()).collect()
}
