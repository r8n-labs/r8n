//! What the comparison is judged against: thresholds, per-metric rules, the
//! environment keys that must match, and the gate policy.
//!
//! A `Policy` is plain data, independent of any file format, so the CLI's
//! `r8n.toml`, other programs can build one however they like.

use serde::{Deserialize, Serialize};

use crate::model::{Direction, MetricKey};

/// How large a change must be to matter. The two kinds are never mixed: an
/// absolute threshold replaces the relative one (docs/03-analysis.md §5).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Threshold {
    /// |relative change| ≥ `value`, and |absolute change| ≥ `min_abs_change`
    /// when that is set (a noise floor in the metric's unit).
    Relative {
        value: f64,
        min_abs_change: Option<f64>,
    },
    /// |absolute change| ≥ `value`, in the metric's unit. For metrics that
    /// are near or cross zero, where a percentage means little.
    Absolute { value: f64 },
}

/// The settings one metric is judged by, after all rules are applied.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub threshold: Threshold,
    /// Samples needed on each side before a statistical test is attempted.
    pub min_samples: usize,
    /// Significance level: a tested change counts only if p < `alpha`.
    pub alpha: f64,
    /// Overrides the direction in the result files. `None` uses theirs.
    pub direction: Option<Direction>,
    /// Report the metric as `ignored` instead of judging it.
    pub ignore: bool,
}

/// Overrides for the metrics whose names match two patterns. A field left
/// `None` does not change what earlier rules or the defaults say.
///
/// Patterns match the whole name, case-sensitively. `*` stands for any run of
/// characters, `/` included, and `?` for exactly one. Everything else is
/// literal, brackets too, because names like `parse[utf8]` are common.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricRule {
    pub benchmark: String,
    pub metric: String,
    /// Relative threshold. Replaces an absolute one from an earlier rule.
    pub threshold: Option<f64>,
    /// Absolute threshold. Replaces a relative one from an earlier rule, and
    /// wins if both are set here.
    pub threshold_abs: Option<f64>,
    /// Used only while the threshold in effect is relative.
    pub min_abs_change: Option<f64>,
    pub min_samples: Option<usize>,
    pub alpha: Option<f64>,
    pub direction: Option<Direction>,
    pub ignore: Option<bool>,
    pub fail_on: Option<FailOn>,
    pub low_confidence: Option<LowConfidence>,
}

/// Matches every metric and changes nothing.
impl Default for MetricRule {
    fn default() -> Self {
        MetricRule {
            benchmark: "*".into(),
            metric: "*".into(),
            threshold: None,
            threshold_abs: None,
            min_abs_change: None,
            min_samples: None,
            alpha: None,
            direction: None,
            ignore: None,
            fail_on: None,
            low_confidence: None,
        }
    }
}

impl MetricRule {
    pub fn matches(&self, key: &MetricKey) -> bool {
        glob(&self.benchmark, &key.benchmark) && glob(&self.metric, &key.metric)
    }
}

/// Greedy matching that backtracks only to the last `*`.
fn glob(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let (mut i, mut j) = (0, 0);
    let mut star = None;
    while j < n.len() {
        if p.get(i) == Some(&'*') {
            star = Some((i, j));
            i += 1;
        } else if p.get(i).is_some_and(|&c| c == '?' || c == n[j]) {
            i += 1;
            j += 1;
        } else if let Some((at, taken)) = star {
            // Let the last `*` take one more character and try again.
            star = Some((at, taken + 1));
            i = at + 1;
            j = taken + 1;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|&c| c == '*')
}

/// Which statuses can fail the gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailOn {
    Regression,
    /// `regression`, plus `inconclusive` results that moved the wrong way.
    Inconclusive,
    Never,
}

/// What to do with a failing candidate whose confidence is `low`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LowConfidence {
    Fail,
    Warn,
}

/// The gate policy, kept apart from the verdict rules: changing it
/// changes the exit code, never a result's status or confidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GatePolicy {
    pub fail_on: FailOn,
    pub low_confidence: LowConfidence,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Policy {
    pub defaults: Rule,
    /// Per-metric overrides, applied in order: for each field, the last
    /// matching rule that sets it wins.
    pub metrics: Vec<MetricRule>,
    /// Environment keys whose values must agree for two runs to be comparable.
    pub env_must_match: Vec<String>,
    /// The gate policy for metrics whose rules do not set their own.
    pub gate: GatePolicy,
}

/// Built-in defaults, chosen from the error rates that
/// `examples/mwu_study.rs` measures.
impl Default for Policy {
    fn default() -> Self {
        Policy {
            defaults: Rule {
                threshold: Threshold::Relative {
                    value: 0.05,
                    min_abs_change: None,
                },
                min_samples: 5,
                alpha: 0.05,
                direction: None,
                ignore: false,
            },
            metrics: Vec::new(),
            env_must_match: ["os", "arch", "cpu"].map(String::from).to_vec(),
            gate: GatePolicy {
                fail_on: FailOn::Regression,
                low_confidence: LowConfidence::Warn,
            },
        }
    }
}

impl Policy {
    fn matching(&self, key: &MetricKey) -> impl Iterator<Item = &MetricRule> {
        self.metrics.iter().filter(move |m| m.matches(key))
    }

    /// The settings that judge one metric.
    pub fn rule_for(&self, key: &MetricKey) -> Rule {
        let mut rule = self.defaults.clone();
        let mut floor = match rule.threshold {
            Threshold::Relative { min_abs_change, .. } => min_abs_change,
            Threshold::Absolute { .. } => None,
        };
        for m in self.matching(key) {
            if let Some(value) = m.threshold {
                rule.threshold = Threshold::Relative {
                    value,
                    min_abs_change: None,
                };
            }
            if let Some(value) = m.threshold_abs {
                rule.threshold = Threshold::Absolute { value };
            }
            floor = m.min_abs_change.or(floor);
            rule.min_samples = m.min_samples.unwrap_or(rule.min_samples);
            rule.alpha = m.alpha.unwrap_or(rule.alpha);
            rule.direction = m.direction.or(rule.direction);
            rule.ignore = m.ignore.unwrap_or(rule.ignore);
        }
        if let Threshold::Relative { min_abs_change, .. } = &mut rule.threshold {
            *min_abs_change = floor;
        }
        rule
    }

    /// The gate policy for one metric. Separate from [`Policy::rule_for`]
    /// because it must not influence the verdict.
    pub fn gate_for(&self, key: &MetricKey) -> GatePolicy {
        self.matching(key).fold(self.gate, |g, m| GatePolicy {
            fail_on: m.fail_on.unwrap_or(g.fail_on),
            low_confidence: m.low_confidence.unwrap_or(g.low_confidence),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_rules() {
        for (pattern, name, expected) in [
            ("parser", "parser", true),
            ("parser", "parser/x", false),
            ("parser", "Parser", false),
            ("parser/*", "parser/a/b", true),
            ("parser/*", "parser/", true),
            ("parser/*", "parser", false),
            ("*", "", true),
            ("*_size", "app_size_size", true),
            ("*a*b", "xaxbxb", true),
            ("*a*b", "xaxbx", false),
            ("**", "a/b", true),
            ("v?", "v1", true),
            ("v?", "v", false),
            ("v?", "v10", false),
            ("caf?", "café", true),
            // Not character classes or alternatives.
            ("parse[utf8]", "parse[utf8]", true),
            ("parse[utf8]", "parseu", false),
            ("{a,b}", "a", false),
            ("", "", true),
            ("", "a", false),
        ] {
            assert_eq!(glob(pattern, name), expected, "{pattern:?} on {name:?}");
        }
    }

    #[test]
    fn glob_does_not_blow_up() {
        assert!(!glob(&"*a".repeat(50), &"a".repeat(49)));
        assert!(!glob(&("*a".repeat(30) + "b"), &"a".repeat(5000)));
    }

    fn key(benchmark: &str, metric: &str) -> MetricKey {
        MetricKey {
            benchmark: benchmark.into(),
            metric: metric.into(),
        }
    }

    #[test]
    fn last_matching_rule_wins_field_by_field() {
        let policy = Policy {
            metrics: vec![
                MetricRule {
                    benchmark: "parser/*".into(),
                    threshold: Some(0.03),
                    alpha: Some(0.01),
                    ..MetricRule::default()
                },
                MetricRule {
                    metric: "duration".into(),
                    threshold: Some(0.10),
                    ..MetricRule::default()
                },
            ],
            ..Policy::default()
        };
        let relative = |value| Threshold::Relative {
            value,
            min_abs_change: None,
        };
        // Both match: threshold from the later one, alpha from the earlier.
        let r = policy.rule_for(&key("parser/a", "duration"));
        assert_eq!((r.threshold, r.alpha), (relative(0.10), 0.01));
        let r = policy.rule_for(&key("parser/a", "memory"));
        assert_eq!((r.threshold, r.alpha), (relative(0.03), 0.01));
        let r = policy.rule_for(&key("http", "memory"));
        assert_eq!(r, Policy::default().defaults);
    }

    #[test]
    fn threshold_kinds_replace_each_other() {
        let rule = |threshold, threshold_abs, min_abs_change| MetricRule {
            threshold,
            threshold_abs,
            min_abs_change,
            ..MetricRule::default()
        };
        let resolve = |metrics| {
            let policy = Policy {
                metrics,
                ..Policy::default()
            };
            policy.rule_for(&key("b", "m")).threshold
        };
        let floor = rule(None, None, Some(1.0));
        let absolute = rule(None, Some(0.2), None);
        let relative = rule(Some(0.1), None, None);
        assert_eq!(
            resolve(vec![floor.clone(), relative.clone()]),
            Threshold::Relative {
                value: 0.1,
                min_abs_change: Some(1.0)
            },
            "a later threshold keeps the floor"
        );
        assert_eq!(
            resolve(vec![floor.clone(), relative.clone(), absolute.clone()]),
            Threshold::Absolute { value: 0.2 }
        );
        assert_eq!(
            resolve(vec![floor, absolute, relative]),
            Threshold::Relative {
                value: 0.1,
                min_abs_change: Some(1.0)
            }
        );
    }

    #[test]
    fn ignore_can_be_undone_and_gate_is_resolved_per_field() {
        let policy = Policy {
            metrics: vec![
                MetricRule {
                    benchmark: "net/*".into(),
                    ignore: Some(true),
                    low_confidence: Some(LowConfidence::Fail),
                    ..MetricRule::default()
                },
                MetricRule {
                    benchmark: "net/stable".into(),
                    ignore: Some(false),
                    fail_on: Some(FailOn::Never),
                    ..MetricRule::default()
                },
            ],
            ..Policy::default()
        };
        assert!(policy.rule_for(&key("net/a", "m")).ignore);
        assert!(!policy.rule_for(&key("net/stable", "m")).ignore);
        assert_eq!(
            policy.gate_for(&key("net/stable", "m")),
            GatePolicy {
                fail_on: FailOn::Never,
                low_confidence: LowConfidence::Fail
            }
        );
        assert_eq!(policy.gate_for(&key("x", "m")), policy.gate);
    }
}
