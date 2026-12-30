//! Parsing a result file (schema v1) into a [`Run`].
//!
//! The JSON is first read into an untyped `serde_json::Value` and then checked
//! field by field. Going through `Value` instead of a `#[derive(Deserialize)]`
//! struct lets us report *every* problem in one pass, each with a path such as
//! `measurements[3].samples`, and notice unknown fields without rejecting them.
//! This module is the only place where the raw shape is turned into the domain
//! model, so the invariants documented on [`Run`] are enforced here.

use std::collections::HashMap;
use std::fmt;

use serde_json::{Map, Value};

use crate::model::{Direction, Measurement, MetricKey, Run};

/// The result file schema version this build reads.
pub const SUPPORTED_SCHEMA_VERSION: u64 = 1;

const RUN_FIELDS: &[&str] = &[
    "schema_version",
    "revision",
    "branch",
    "timestamp",
    "environment",
    "measurements",
];
const MEASUREMENT_FIELDS: &[&str] = &[
    "benchmark",
    "metric",
    "unit",
    "direction",
    "samples",
    "value",
];

/// One problem found in a result file, located by a path such as
/// `measurements[3].samples`. The path is empty for the document as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub path: String,
    pub message: String,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.path.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

/// A successfully parsed run, with warnings that did not stop parsing
/// (unknown fields, merged duplicate keys).
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub run: Run,
    pub warnings: Vec<Issue>,
}

#[derive(Debug)]
pub enum ParseError {
    /// The input is not JSON at all.
    Syntax(serde_json::Error),
    /// The input is JSON but breaks the schema. `errors` is never empty.
    Invalid {
        errors: Vec<Issue>,
        warnings: Vec<Issue>,
    },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Syntax(e) => write!(f, "invalid JSON: {e}"),
            ParseError::Invalid { errors, .. } => {
                for (i, e) in errors.iter().enumerate() {
                    if i > 0 {
                        f.write_str("\n")?;
                    }
                    write!(f, "{e}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ParseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ParseError::Syntax(e) => Some(e),
            ParseError::Invalid { .. } => None,
        }
    }
}

/// Parse, validate and normalize a result file.
///
/// Normalization: `value: x` becomes `samples: [x]`, and measurements that
/// share a `(benchmark, metric)` key are merged by concatenating their samples
/// (with a warning). Optional fields may be `null`, which means absent.
pub fn parse_run(json: &str) -> Result<Parsed, ParseError> {
    let value: Value = serde_json::from_str(json).map_err(ParseError::Syntax)?;
    let mut checker = Checker::default();
    let run = checker.run(&value);
    match run {
        Some(run) if checker.errors.is_empty() => Ok(Parsed {
            run,
            warnings: checker.warnings,
        }),
        _ => Err(ParseError::Invalid {
            errors: checker.errors,
            warnings: checker.warnings,
        }),
    }
}

#[derive(Default)]
struct Checker {
    errors: Vec<Issue>,
    warnings: Vec<Issue>,
}

impl Checker {
    fn error(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.errors.push(Issue {
            path: path.into(),
            message: message.into(),
        });
    }

    fn warn(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.warnings.push(Issue {
            path: path.into(),
            message: message.into(),
        });
    }

    fn run(&mut self, value: &Value) -> Option<Run> {
        let Some(obj) = value.as_object() else {
            self.error(
                "",
                format!(
                    "expected a JSON object at the top level, found {}",
                    kind(value)
                ),
            );
            return None;
        };

        // Check the version first: a file from a newer schema may be shaped
        // differently, and a list of follow-on errors would only mislead.
        let schema_version = self.schema_version(obj)?;
        self.unknown_fields(obj, "", RUN_FIELDS);

        let revision = self.optional_string(obj, "", "revision");
        let branch = self.optional_string(obj, "", "branch");
        let timestamp = self.optional_string(obj, "", "timestamp");
        let environment = self.environment(obj);
        let measurements = self.measurements(obj);

        Some(Run {
            schema_version,
            revision,
            branch,
            timestamp,
            environment,
            measurements: measurements?,
        })
    }

    fn schema_version(&mut self, obj: &Map<String, Value>) -> Option<u64> {
        let path = "schema_version";
        match obj.get(path) {
            None | Some(Value::Null) => {
                self.error(path, "required field is missing");
                None
            }
            Some(v) => match v.as_u64() {
                Some(SUPPORTED_SCHEMA_VERSION) => Some(SUPPORTED_SCHEMA_VERSION),
                Some(n) if n > SUPPORTED_SCHEMA_VERSION => {
                    self.error(
                        path,
                        format!(
                            "unsupported version {n}; this r8n reads version {SUPPORTED_SCHEMA_VERSION} (a newer r8n may read it)"
                        ),
                    );
                    None
                }
                Some(n) => {
                    self.error(
                        path,
                        format!("unsupported version {n}; expected {SUPPORTED_SCHEMA_VERSION}"),
                    );
                    None
                }
                None => {
                    self.error(path, format!("expected an integer, found {}", describe(v)));
                    None
                }
            },
        }
    }

    fn optional_string(
        &mut self,
        obj: &Map<String, Value>,
        base: &str,
        key: &str,
    ) -> Option<String> {
        match obj.get(key) {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(v) => {
                self.error(
                    join(base, key),
                    format!("expected a string, found {}", describe(v)),
                );
                None
            }
        }
    }

    fn required_name(&mut self, obj: &Map<String, Value>, base: &str, key: &str) -> Option<String> {
        let path = join(base, key);
        match obj.get(key) {
            None | Some(Value::Null) => {
                self.error(path, "required field is missing");
                None
            }
            Some(Value::String(s)) if s.is_empty() => {
                self.error(path, "must not be empty");
                None
            }
            Some(Value::String(s)) => Some(s.clone()),
            Some(v) => {
                self.error(path, format!("expected a string, found {}", describe(v)));
                None
            }
        }
    }

    fn environment(
        &mut self,
        obj: &Map<String, Value>,
    ) -> std::collections::BTreeMap<String, String> {
        let mut env = std::collections::BTreeMap::new();
        match obj.get("environment") {
            None | Some(Value::Null) => {}
            Some(Value::Object(map)) => {
                for (key, v) in map {
                    match v {
                        Value::String(s) => {
                            env.insert(key.clone(), s.clone());
                        }
                        Value::Number(_) | Value::Bool(_) => self.error(
                            format!("environment.{key}"),
                            format!("expected a string, found {}; write it as \"{v}\"", kind(v)),
                        ),
                        _ => self.error(
                            format!("environment.{key}"),
                            format!("expected a string, found {}", kind(v)),
                        ),
                    }
                }
            }
            Some(v) => self.error(
                "environment",
                format!("expected an object, found {}", describe(v)),
            ),
        }
        env
    }

    fn measurements(&mut self, obj: &Map<String, Value>) -> Option<Vec<Measurement>> {
        let path = "measurements";
        let items = match obj.get(path) {
            None | Some(Value::Null) => {
                self.error(path, "required field is missing");
                return None;
            }
            Some(Value::Array(items)) => items,
            Some(v) => {
                self.error(path, format!("expected an array, found {}", describe(v)));
                return None;
            }
        };
        if items.is_empty() {
            self.error(path, "must contain at least one measurement");
            return None;
        }

        let parsed: Vec<Option<Measurement>> = items
            .iter()
            .enumerate()
            .map(|(i, v)| self.measurement(i, v))
            .collect();
        self.merge(parsed)
    }

    fn measurement(&mut self, index: usize, value: &Value) -> Option<Measurement> {
        let path = format!("measurements[{index}]");
        let Some(obj) = value.as_object() else {
            self.error(
                path,
                format!("expected an object, found {}", describe(value)),
            );
            return None;
        };
        let errors_before = self.errors.len();
        self.unknown_fields(obj, &path, MEASUREMENT_FIELDS);

        let benchmark = self.required_name(obj, &path, "benchmark");
        let metric = self.required_name(obj, &path, "metric");
        let unit = self.required_name(obj, &path, "unit");
        let direction = self.direction(obj, &path);
        let samples = self.samples(obj, &path);

        if self.errors.len() > errors_before {
            return None;
        }
        Some(Measurement {
            key: MetricKey {
                benchmark: benchmark?,
                metric: metric?,
            },
            unit: unit?,
            direction,
            samples: samples?,
        })
    }

    /// `None` when absent or invalid; an invalid value is recorded as an
    /// error, which `measurement` notices through the error count.
    fn direction(&mut self, obj: &Map<String, Value>, base: &str) -> Option<Direction> {
        match obj.get("direction") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => match Direction::from_str(s) {
                Some(d) => Some(d),
                None => {
                    self.error(
                        join(base, "direction"),
                        format!(
                            "must be \"lower_is_better\" or \"higher_is_better\", found \"{s}\""
                        ),
                    );
                    None
                }
            },
            Some(v) => {
                self.error(
                    join(base, "direction"),
                    format!("expected a string, found {}", describe(v)),
                );
                None
            }
        }
    }

    fn samples(&mut self, obj: &Map<String, Value>, base: &str) -> Option<Vec<f64>> {
        let samples = obj.get("samples").filter(|v| !v.is_null());
        let value = obj.get("value").filter(|v| !v.is_null());
        match (samples, value) {
            (Some(_), Some(_)) => {
                self.error(base, "has both `samples` and `value`; give exactly one");
                None
            }
            (None, None) => {
                self.error(
                    base,
                    "needs `samples` (repeated measurements) or `value` (a single one)",
                );
                None
            }
            (None, Some(v)) => self.number(v, &join(base, "value")).map(|x| vec![x]),
            (Some(Value::Array(items)), None) => {
                let path = join(base, "samples");
                if items.is_empty() {
                    self.error(path, "must not be empty");
                    return None;
                }
                let values: Vec<Option<f64>> = items
                    .iter()
                    .enumerate()
                    .map(|(j, v)| self.number(v, &format!("{path}[{j}]")))
                    .collect();
                values.into_iter().collect()
            }
            (Some(v), None) => {
                self.error(
                    join(base, "samples"),
                    format!("expected an array of numbers, found {}", describe(v)),
                );
                None
            }
        }
    }

    fn number(&mut self, value: &Value, path: &str) -> Option<f64> {
        match value.as_f64() {
            // serde_json cannot produce NaN or infinity from text, but keep
            // the check so the invariant does not depend on that detail.
            Some(x) if x.is_finite() => Some(x),
            Some(_) => {
                self.error(path, "must be a finite number");
                None
            }
            None => {
                self.error(
                    path,
                    format!("expected a number, found {}", describe(value)),
                );
                None
            }
        }
    }

    /// Merge measurements that share a key. Entries that failed validation
    /// (`None`) are skipped, but conflicts among the rest are still reported.
    fn merge(&mut self, parsed: Vec<Option<Measurement>>) -> Option<Vec<Measurement>> {
        let mut out: Vec<Measurement> = Vec::new();
        // key -> (position in `out`, index in the file of its first occurrence)
        let mut seen: HashMap<MetricKey, (usize, usize)> = HashMap::new();
        let mut all_valid = true;

        for (index, m) in parsed.into_iter().enumerate() {
            let Some(m) = m else {
                all_valid = false;
                continue;
            };
            let Some(&(pos, first)) = seen.get(&m.key) else {
                seen.insert(m.key.clone(), (out.len(), index));
                out.push(m);
                continue;
            };
            let path = format!("measurements[{index}]");
            let target = &mut out[pos];
            if target.unit != m.unit {
                let message = format!(
                    "is \"{}\" but measurements[{first}] has the same key with unit \"{}\"",
                    m.unit, target.unit
                );
                self.error(join(&path, "unit"), message);
                continue;
            }
            match (target.direction, m.direction) {
                (Some(a), Some(b)) if a != b => {
                    let message = format!(
                        "is \"{b}\" but measurements[{first}] has the same key with direction \"{a}\""
                    );
                    self.error(join(&path, "direction"), message);
                    continue;
                }
                (None, Some(b)) => target.direction = Some(b),
                _ => {}
            }
            target.samples.extend(m.samples);
            let key = target.key.to_string();
            self.warn(
                path,
                format!("same key as measurements[{first}] ({key}); samples merged"),
            );
        }
        all_valid.then_some(out)
    }

    fn unknown_fields(&mut self, obj: &Map<String, Value>, base: &str, known: &[&str]) {
        for key in obj.keys() {
            if known.contains(&key.as_str()) {
                continue;
            }
            let message = match closest(key, known) {
                Some(s) => format!("unknown field, ignored (did you mean `{s}`?)"),
                None => "unknown field, ignored".to_string(),
            };
            self.warn(join(base, key), message);
        }
    }
}

fn join(base: &str, key: &str) -> String {
    if base.is_empty() {
        key.to_string()
    } else {
        format!("{base}.{key}")
    }
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// The JSON type, plus the value itself when it is short enough to help.
fn describe(value: &Value) -> String {
    match value {
        Value::Bool(_) | Value::Number(_) => format!("{} {value}", kind(value)),
        Value::String(s) if s.chars().count() <= 32 => format!("string \"{s}\""),
        _ => kind(value).to_string(),
    }
}

/// A known field name within edit distance 2 of `key` (ignoring case), to
/// catch typos such as `sampels` that would otherwise be silently ignored.
fn closest<'a>(key: &str, known: &[&'a str]) -> Option<&'a str> {
    let key = key.to_lowercase();
    known
        .iter()
        .map(|k| (edit_distance(&key, k), *k))
        .filter(|(d, _)| *d <= 2)
        .min_by_key(|(d, _)| *d)
        .map(|(_, k)| k)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let substitute = prev[j] + usize::from(ca != *cb);
            cur.push(substitute.min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(json: &str) -> Parsed {
        parse_run(json).unwrap_or_else(|e| panic!("expected valid input, got:\n{e}"))
    }

    fn errors(json: &str) -> Vec<String> {
        match parse_run(json) {
            Ok(_) => panic!("expected invalid input"),
            Err(ParseError::Syntax(e)) => panic!("expected a schema error, got syntax error {e}"),
            Err(ParseError::Invalid { errors, .. }) => {
                errors.iter().map(ToString::to_string).collect()
            }
        }
    }

    fn one(measurement: &str) -> String {
        format!(r#"{{"schema_version": 1, "measurements": [{measurement}]}}"#)
    }

    #[test]
    fn minimal_run() {
        let p = ok(&one(
            r#"{"benchmark": "b", "metric": "m", "unit": "ms", "samples": [1, 2.5]}"#,
        ));
        assert!(p.warnings.is_empty());
        let m = &p.run.measurements[0];
        assert_eq!(m.key.to_string(), "b › m");
        assert_eq!(m.samples, vec![1.0, 2.5]);
        assert_eq!(m.direction, None);
        assert_eq!(p.run.schema_version, 1);
        assert!(p.run.environment.is_empty());
    }

    #[test]
    fn value_becomes_one_sample() {
        let p = ok(&one(
            r#"{"benchmark": "b", "metric": "m", "unit": "MB", "direction": "higher_is_better", "value": 81.2}"#,
        ));
        let m = &p.run.measurements[0];
        assert_eq!(m.samples, vec![81.2]);
        assert_eq!(m.direction, Some(Direction::HigherIsBetter));
    }

    #[test]
    fn null_optional_fields_mean_absent() {
        let p = ok(
            r#"{"schema_version": 1, "revision": null, "environment": null,
            "measurements": [{"benchmark": "b", "metric": "m", "unit": "ms", "direction": null,
                              "samples": [1], "value": null}]}"#,
        );
        assert_eq!(p.run.revision, None);
        assert_eq!(p.run.measurements[0].direction, None);
    }

    #[test]
    fn duplicate_keys_merge_with_warning() {
        let p = ok(&one(
            r#"{"benchmark": "b", "metric": "m", "unit": "ms", "samples": [1, 2]},
               {"benchmark": "other", "metric": "m", "unit": "ms", "value": 9},
               {"benchmark": "b", "metric": "m", "unit": "ms", "direction": "lower_is_better", "samples": [3]}"#,
        ));
        assert_eq!(p.run.measurements.len(), 2);
        let m = &p.run.measurements[0];
        assert_eq!(m.samples, vec![1.0, 2.0, 3.0]);
        assert_eq!(
            m.direction,
            Some(Direction::LowerIsBetter),
            "direction filled from the later entry"
        );
        assert_eq!(
            p.run.measurements[1].key.benchmark, "other",
            "first-appearance order kept"
        );
        assert_eq!(p.warnings.len(), 1);
        assert_eq!(p.warnings[0].path, "measurements[2]");
        assert!(p.warnings[0].message.contains("measurements[0]"));
    }

    #[test]
    fn duplicate_keys_with_conflicting_unit_or_direction() {
        let e = errors(&one(
            r#"{"benchmark": "b", "metric": "m", "unit": "ms", "samples": [1]},
               {"benchmark": "b", "metric": "m", "unit": "s", "samples": [2]}"#,
        ));
        assert_eq!(e.len(), 1);
        assert!(e[0].starts_with("measurements[1].unit: is \"s\""), "{e:?}");

        let e = errors(&one(
            r#"{"benchmark": "b", "metric": "m", "unit": "ms", "direction": "lower_is_better", "samples": [1]},
               {"benchmark": "b", "metric": "m", "unit": "ms", "direction": "higher_is_better", "samples": [2]}"#,
        ));
        assert!(e[0].starts_with("measurements[1].direction:"), "{e:?}");
    }

    #[test]
    fn keys_are_case_sensitive() {
        let p = ok(&one(
            r#"{"benchmark": "B", "metric": "m", "unit": "ms", "value": 1},
               {"benchmark": "b", "metric": "m", "unit": "ms", "value": 1}"#,
        ));
        assert_eq!(p.run.measurements.len(), 2);
        assert!(p.warnings.is_empty());
    }

    #[test]
    fn unknown_fields_warn_and_suggest() {
        let p = ok(r#"{"schema_version": 1, "tool": "hyperfine",
            "measurements": [{"benchmark": "b", "metric": "m", "unit": "ms", "value": 1, "sampels": [1]}]}"#);
        let w: Vec<String> = p.warnings.iter().map(ToString::to_string).collect();
        assert_eq!(
            w,
            vec![
                "tool: unknown field, ignored",
                "measurements[0].sampels: unknown field, ignored (did you mean `samples`?)",
            ]
        );
    }

    #[test]
    fn reports_every_error_in_one_pass() {
        let e = errors(&one(r#"{"benchmark": "", "metric": 3, "samples": []},
               {"benchmark": "b", "metric": "m", "unit": "ms", "samples": [1, "2"], "direction": "down"}"#));
        assert_eq!(
            e,
            vec![
                "measurements[0].benchmark: must not be empty",
                "measurements[0].metric: expected a string, found number 3",
                "measurements[0].unit: required field is missing",
                "measurements[0].samples: must not be empty",
                "measurements[1].direction: must be \"lower_is_better\" or \"higher_is_better\", found \"down\"",
                "measurements[1].samples[1]: expected a number, found string \"2\"",
            ]
        );
    }

    #[test]
    fn samples_and_value_are_exclusive() {
        let e = errors(&one(
            r#"{"benchmark": "b", "metric": "m", "unit": "ms", "samples": [1], "value": 1}"#,
        ));
        assert_eq!(
            e,
            vec!["measurements[0]: has both `samples` and `value`; give exactly one"]
        );
        let e = errors(&one(r#"{"benchmark": "b", "metric": "m", "unit": "ms"}"#));
        assert!(e[0].starts_with("measurements[0]: needs `samples`"));
    }

    #[test]
    fn schema_version_rules() {
        let e = errors(r#"{"measurements": []}"#);
        assert_eq!(
            e,
            vec!["schema_version: required field is missing"],
            "stops before other errors"
        );
        let e = errors(r#"{"schema_version": 2, "whatever": true}"#);
        assert!(e[0].starts_with("schema_version: unsupported version 2"));
        let e = errors(r#"{"schema_version": "1", "measurements": []}"#);
        assert_eq!(
            e,
            vec!["schema_version: expected an integer, found string \"1\""]
        );
        let e = errors(r#"{"schema_version": 1.5, "measurements": []}"#);
        assert_eq!(
            e,
            vec!["schema_version: expected an integer, found number 1.5"]
        );
    }

    #[test]
    fn top_level_shape() {
        assert_eq!(
            errors("[]"),
            vec!["expected a JSON object at the top level, found array"]
        );
        assert_eq!(
            errors(r#"{"schema_version": 1, "measurements": []}"#),
            vec!["measurements: must contain at least one measurement"]
        );
        assert!(matches!(parse_run("{"), Err(ParseError::Syntax(_))));
    }

    #[test]
    fn environment_values_must_be_strings() {
        let e = errors(
            r#"{"schema_version": 1, "environment": {"os": "linux", "cpu_count": 8},
            "measurements": [{"benchmark": "b", "metric": "m", "unit": "ms", "value": 1}]}"#,
        );
        assert_eq!(
            e,
            vec!["environment.cpu_count: expected a string, found number; write it as \"8\""]
        );
    }

    #[test]
    fn edit_distance_basics() {
        assert_eq!(edit_distance("sampels", "samples"), 2);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(closest("Unit", MEASUREMENT_FIELDS), Some("unit"));
        assert_eq!(closest("tool", MEASUREMENT_FIELDS), None);
    }
}
