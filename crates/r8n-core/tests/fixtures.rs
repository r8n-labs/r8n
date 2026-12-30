//! Fixture tests: every file under `tests/fixtures/invalid` has an expected
//! first error here, and every valid fixture and example parses. Each file is
//! also checked against the published JSON Schema so the hand-written schema
//! and the parser cannot drift apart unnoticed.

use std::fs;
use std::path::{Path, PathBuf};

use r8n_core::{ParseError, RUN_SCHEMA_V1, parse_run};

/// (file, expected first error, whether the JSON Schema can also reject it).
/// Rules that relate two measurements cannot be expressed in JSON Schema.
const INVALID: &[(&str, &str, bool)] = &[
    (
        "not-object.json",
        "expected a JSON object at the top level, found array",
        true,
    ),
    ("syntax-error.json", "invalid JSON", false),
    (
        "missing-schema-version.json",
        "schema_version: required field is missing",
        true,
    ),
    (
        "future-schema-version.json",
        "schema_version: unsupported version 2",
        true,
    ),
    (
        "missing-measurements.json",
        "measurements: required field is missing",
        true,
    ),
    (
        "empty-measurements.json",
        "measurements: must contain at least one measurement",
        true,
    ),
    (
        "empty-samples.json",
        "measurements[0].samples: must not be empty",
        true,
    ),
    (
        "samples-and-value.json",
        "measurements[0]: has both `samples` and `value`",
        true,
    ),
    (
        "no-samples-or-value.json",
        "measurements[0]: needs `samples`",
        true,
    ),
    (
        "non-numeric-sample.json",
        "measurements[0].samples[1]: expected a number, found string \"2.5\"",
        true,
    ),
    (
        "bad-direction.json",
        "measurements[0].direction: must be \"lower_is_better\" or \"higher_is_better\"",
        true,
    ),
    (
        "empty-benchmark.json",
        "measurements[0].benchmark: must not be empty",
        true,
    ),
    (
        "missing-unit.json",
        "measurements[0].unit: required field is missing",
        true,
    ),
    (
        "measurement-not-object.json",
        "measurements[0]: expected an object, found string",
        true,
    ),
    (
        "environment-number.json",
        "environment.cpu_count: expected a string, found number",
        true,
    ),
    (
        "duplicate-unit-conflict.json",
        "measurements[1].unit: is \"s\" but measurements[0]",
        false,
    ),
    (
        "duplicate-direction-conflict.json",
        "measurements[1].direction: is \"higher_is_better\"",
        false,
    ),
];

fn fixtures(sub: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(sub)
}

fn json_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    files
}

fn schema() -> jsonschema::Validator {
    let schema: serde_json::Value = serde_json::from_str(RUN_SCHEMA_V1).expect("schema is JSON");
    jsonschema::draft202012::new(&schema).expect("schema is a valid draft 2020-12 schema")
}

fn schema_accepts(validator: &jsonschema::Validator, text: &str) -> Option<bool> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    Some(validator.is_valid(&value))
}

#[test]
fn invalid_fixtures_report_expected_error() {
    let validator = schema();
    let files = json_files(&fixtures("invalid"));
    for path in &files {
        let name = path.file_name().unwrap().to_str().unwrap();
        let &(_, expected, schema_rejects) = INVALID
            .iter()
            .find(|(file, _, _)| *file == name)
            .unwrap_or_else(|| panic!("{name} has no expectation in INVALID"));
        let text = fs::read_to_string(path).unwrap();

        let first = match parse_run(&text) {
            Ok(_) => panic!("{name}: parsed, but should be invalid"),
            Err(e @ ParseError::Syntax(_)) => e.to_string(),
            Err(ParseError::Invalid { errors, .. }) => errors[0].to_string(),
        };
        assert!(
            first.starts_with(expected),
            "{name}: got `{first}`, expected `{expected}…`"
        );

        if schema_rejects {
            assert_eq!(
                schema_accepts(&validator, &text),
                Some(false),
                "{name}: JSON Schema accepts it"
            );
        }
    }
    assert_eq!(
        files.len(),
        INVALID.len(),
        "INVALID lists a file that does not exist"
    );
}

#[test]
fn valid_fixtures_and_examples_parse_and_match_schema() {
    let validator = schema();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let files: Vec<PathBuf> = [
        json_files(&fixtures("valid")),
        json_files(&examples),
        json_files(&examples.join("compare")),
    ]
    .concat();
    assert!(files.len() >= 6, "fixtures not found");
    for path in &files {
        let text = fs::read_to_string(path).unwrap();
        if let Err(e) = parse_run(&text) {
            panic!("{}:\n{e}", path.display());
        }
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let errs: Vec<String> = validator
            .iter_errors(&v)
            .map(|e| format!("{e} at {}", e.instance_path()))
            .collect();
        assert!(errs.is_empty(), "{}: {errs:?}", path.display());
    }
}

#[test]
fn examples_have_no_warnings() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for path in [json_files(&examples), json_files(&examples.join("compare"))].concat() {
        let parsed = parse_run(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(
            parsed.warnings.is_empty(),
            "{}: {:?}",
            path.display(),
            parsed.warnings
        );
    }
}
