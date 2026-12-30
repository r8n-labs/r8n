//! `r8n.toml` → [`Policy`]. Unlike result files, which other tools write, this
//! file is written by hand, so anything unknown is an error, not a warning.

use r8n_core::{Direction, FailOn, LowConfidence, MetricRule, Policy, Threshold};
use serde::{Deserialize, Deserializer, de::Error};

pub const DEFAULT_FILE: &str = "r8n.toml";

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Config {
    defaults: Defaults,
    gate: Gate,
    environment: Environment,
    metric: Vec<Metric>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Defaults {
    threshold: Option<Ratio>,
    alpha: Option<Alpha>,
    min_samples: Option<MinSamples>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Gate {
    fail_on: Option<FailOn>,
    low_confidence: Option<LowConfidence>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Environment {
    must_match: Option<Vec<String>>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Metric {
    benchmark: Option<String>,
    metric: Option<String>,
    threshold: Option<Ratio>,
    threshold_abs: Option<Amount>,
    min_abs_change: Option<Amount>,
    min_samples: Option<MinSamples>,
    alpha: Option<Alpha>,
    direction: Option<Direction>,
    ignore: Option<bool>,
    fail_on: Option<FailOn>,
    low_confidence: Option<LowConfidence>,
}

/// Parse a configuration file on top of the built-in defaults.
pub fn parse(text: &str) -> Result<Policy, String> {
    let config: Config = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut policy = Policy::default();

    let d = config.defaults;
    if let Some(Ratio(value)) = d.threshold {
        policy.defaults.threshold = Threshold::Relative {
            value,
            min_abs_change: None,
        };
    }
    if let Some(Alpha(alpha)) = d.alpha {
        policy.defaults.alpha = alpha;
    }
    if let Some(MinSamples(n)) = d.min_samples {
        policy.defaults.min_samples = n;
    }
    if let Some(fail_on) = config.gate.fail_on {
        policy.gate.fail_on = fail_on;
    }
    if let Some(low_confidence) = config.gate.low_confidence {
        policy.gate.low_confidence = low_confidence;
    }
    if let Some(keys) = config.environment.must_match {
        policy.env_must_match = keys;
    }
    for (i, m) in config.metric.into_iter().enumerate() {
        policy
            .metrics
            .push(rule(m).map_err(|e| format!("[[metric]] #{}: {e}", i + 1))?);
    }
    Ok(policy)
}

fn rule(m: Metric) -> Result<MetricRule, &'static str> {
    if m.benchmark.is_none() && m.metric.is_none() {
        return Err("needs `benchmark` or `metric`; settings for everything go in [defaults]");
    }
    if m.threshold_abs.is_some() && (m.threshold.is_some() || m.min_abs_change.is_some()) {
        return Err("`threshold_abs` cannot be combined with `threshold` or `min_abs_change`");
    }
    let any = || "*".to_string();
    Ok(MetricRule {
        benchmark: m.benchmark.unwrap_or_else(any),
        metric: m.metric.unwrap_or_else(any),
        threshold: m.threshold.map(|x| x.0),
        threshold_abs: m.threshold_abs.map(|x| x.0),
        min_abs_change: m.min_abs_change.map(|x| x.0),
        min_samples: m.min_samples.map(|x| x.0),
        alpha: m.alpha.map(|x| x.0),
        direction: m.direction,
        ignore: m.ignore,
        fail_on: m.fail_on,
        low_confidence: m.low_confidence,
    })
}

// Checked while deserializing, so that errors point at the line.

/// `"5%"` or `0.05`.
struct Ratio(f64);

impl<'de> Deserialize<'de> for Ratio {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = match toml::Value::deserialize(d)? {
            toml::Value::String(s) => s,
            toml::Value::Float(x) => x.to_string(),
            toml::Value::Integer(x) => x.to_string(),
            _ => return Err(D::Error::custom("expected a threshold like \"5%\" or 0.05")),
        };
        parse_threshold(&text).map(Ratio).map_err(D::Error::custom)
    }
}

/// A size in the metric's own unit.
struct Amount(f64);

impl<'de> Deserialize<'de> for Amount {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let x = f64::deserialize(d)?;
        if x.is_finite() && x >= 0.0 {
            Ok(Amount(x))
        } else {
            Err(D::Error::custom("must be zero or positive"))
        }
    }
}

struct Alpha(f64);

impl<'de> Deserialize<'de> for Alpha {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let x = f64::deserialize(d)?;
        check_alpha(x).map(Alpha).map_err(D::Error::custom)
    }
}

struct MinSamples(usize);

impl<'de> Deserialize<'de> for MinSamples {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match usize::deserialize(d)? {
            0 | 1 => Err(D::Error::custom("must be at least 2")),
            n => Ok(MinSamples(n)),
        }
    }
}

/// `5%` → 0.05 and `0.05` → 0.05. A bare number from 1 up is refused rather
/// than guessed: `1` is more likely meant as 1% than as 100%, which would let
/// almost every regression pass.
pub fn parse_threshold(s: &str) -> Result<f64, String> {
    let (number, percent) = match s.trim().strip_suffix('%') {
        Some(n) => (n.trim(), true),
        None => (s.trim(), false),
    };
    let x: f64 = number
        .parse()
        .map_err(|_| format!("`{s}` is not a number; write e.g. 5% or 0.05"))?;
    if !x.is_finite() || x < 0.0 {
        return Err(format!("`{s}` must be zero or positive"));
    }
    if percent {
        Ok(x / 100.0)
    } else if x >= 1.0 {
        Err(format!("`{s}` is ambiguous; write {s}% or {}", x / 100.0))
    } else {
        Ok(x)
    }
}

pub fn parse_alpha(s: &str) -> Result<f64, String> {
    check_alpha(s.trim().parse().unwrap_or(f64::NAN)).map_err(|e| format!("`{s}` {e}"))
}

fn check_alpha(x: f64) -> Result<f64, &'static str> {
    if x > 0.0 && x < 1.0 {
        Ok(x)
    } else {
        Err("must be a number between 0 and 1, e.g. 0.05")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alphas() {
        assert_eq!(parse_alpha("0.01"), Ok(0.01));
        for bad in ["0", "1", "5", "-0.1", "5%", "nan", "x"] {
            assert!(parse_alpha(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn thresholds() {
        assert_eq!(parse_threshold("5%"), Ok(0.05));
        assert_eq!(parse_threshold("0.05"), Ok(0.05));
        assert_eq!(parse_threshold(" 2.5 % "), Ok(0.025));
        assert_eq!(parse_threshold("0"), Ok(0.0));
        assert!(parse_threshold("5").unwrap_err().contains("ambiguous"));
        assert!(
            parse_threshold("1")
                .unwrap_err()
                .contains("write 1% or 0.01")
        );
        assert_eq!(parse_threshold("100%"), Ok(1.0));
        assert!(parse_threshold("-1%").is_err());
        assert!(parse_threshold("abc").is_err());
        assert!(parse_threshold("inf").is_err());
    }

    #[test]
    fn an_empty_file_is_the_defaults() {
        assert_eq!(parse(""), Ok(Policy::default()));
    }

    #[test]
    fn every_setting_arrives() {
        let policy = parse(
            r#"
            [defaults]
            threshold = "3%"
            alpha = 0.01
            min_samples = 8

            [gate]
            fail_on = "inconclusive"
            low_confidence = "fail"

            [environment]
            must_match = ["cpu", "gpu"]

            [[metric]]
            benchmark = "parser/*"
            threshold = 0.1
            min_abs_change = 2
            min_samples = 4
            alpha = 0.2
            direction = "higher_is_better"
            ignore = true
            fail_on = "never"
            low_confidence = "warn"

            [[metric]]
            metric = "slack"
            threshold_abs = 0.5
            "#,
        )
        .unwrap();
        let mut expected = Policy::default();
        expected.defaults.threshold = Threshold::Relative {
            value: 0.03,
            min_abs_change: None,
        };
        expected.defaults.alpha = 0.01;
        expected.defaults.min_samples = 8;
        expected.gate.fail_on = FailOn::Inconclusive;
        expected.gate.low_confidence = LowConfidence::Fail;
        expected.env_must_match = vec!["cpu".into(), "gpu".into()];
        expected.metrics = vec![
            MetricRule {
                benchmark: "parser/*".into(),
                metric: "*".into(),
                threshold: Some(0.1),
                threshold_abs: None,
                min_abs_change: Some(2.0),
                min_samples: Some(4),
                alpha: Some(0.2),
                direction: Some(Direction::HigherIsBetter),
                ignore: Some(true),
                fail_on: Some(FailOn::Never),
                low_confidence: Some(LowConfidence::Warn),
            },
            MetricRule {
                metric: "slack".into(),
                threshold_abs: Some(0.5),
                ..MetricRule::default()
            },
        ];
        assert_eq!(policy, expected);
    }

    #[test]
    fn mistakes_are_errors_that_say_where() {
        for (text, expected) in [
            ("[defaults]\nthreshold = 5", "ambiguous"),
            ("[defaults]\nthreshold = 5", "line 2"),
            ("[defaults]\nthreshold = true", "expected a threshold"),
            (
                "[defaults]\nthreshhold = \"5%\"",
                "unknown field `threshhold`",
            ),
            ("[defaults]\nalpha = 1.5", "between 0 and 1"),
            ("[defaults]\nmin_samples = 1", "at least 2"),
            (
                "[defaults]\ndirection = \"lower_is_better\"",
                "unknown field",
            ),
            ("[[metrics]]\nmetric = \"x\"", "unknown field `metrics`"),
            ("[gate]\nfail_on = \"always\"", "unknown variant `always`"),
            (
                "[[metric]]\nmetric = \"a\"\n[[metric]]\nignore = true",
                "[[metric]] #2: needs `benchmark` or `metric`",
            ),
            (
                "[[metric]]\nmetric = \"a\"\nthreshold = \"1%\"\nthreshold_abs = 1.0",
                "cannot be combined",
            ),
            (
                "[[metric]]\nmetric = \"a\"\nthreshold_abs = -1.0",
                "zero or positive",
            ),
            ("[gate", "line 1"),
        ] {
            let error = parse(text).unwrap_err();
            assert!(error.contains(expected), "{text}\n→ {error}");
        }
    }
}
