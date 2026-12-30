//! Reports for people. Both formats show the same cells in the same order;
//! the JSON report is the complete, stable output.

pub mod markdown;
pub mod text;

use r8n_core::report::{Change, Confidence, Gate, MetricComparison, NoteCode, Report, Status};
use r8n_core::stats::Summary;
use r8n_core::{MetricKey, Threshold};

use crate::plural;

/// What the report itself does not know.
pub struct Context {
    /// How the inputs are shown: file names or `<stdin>`.
    pub baseline: String,
    pub current: String,
    pub config: Option<String>,
    /// Also list unchanged and ignored metrics.
    pub show_all: bool,
}

/// Most urgent first. The order of the tables and of the counts.
const ORDER: [Status; 8] = [
    Status::Regression,
    Status::Inconclusive,
    Status::Invalid,
    Status::Improvement,
    Status::Missing,
    Status::New,
    Status::Unchanged,
    Status::Ignored,
];

/// Quiet results are only listed on request.
fn is_quiet(status: Status) -> bool {
    matches!(status, Status::Unchanged | Status::Ignored)
}

/// Results by urgency, those that fail the gate first within a status; the
/// rest stay sorted by key.
fn rows(report: &Report, quiet: bool) -> Vec<&MetricComparison> {
    let mut rows: Vec<_> = report
        .results
        .iter()
        .filter(|r| is_quiet(r.status) == quiet)
        .collect();
    rows.sort_by_key(|r| {
        (
            ORDER.iter().position(|s| *s == r.status),
            !report.gate.failing.contains(&r.key),
        )
    });
    rows
}

/// `6 metrics: 2 regressions, 1 improvement, 3 unchanged`
fn counts(report: &Report) -> String {
    let s = &report.summary;
    let parts: Vec<String> = ORDER
        .iter()
        .map(|status| match status {
            Status::Regression => (s.regression, "regression", "regressions"),
            Status::Inconclusive => (s.inconclusive, "inconclusive", "inconclusive"),
            Status::Invalid => (s.invalid, "invalid", "invalid"),
            Status::Improvement => (s.improvement, "improvement", "improvements"),
            Status::Missing => (s.missing, "missing", "missing"),
            Status::New => (s.new, "new", "new"),
            Status::Unchanged => (s.unchanged, "unchanged", "unchanged"),
            Status::Ignored => (s.ignored, "ignored", "ignored"),
        })
        .filter(|(n, _, _)| *n > 0)
        .map(|(n, one, many)| format!("{n} {}", if n == 1 { one } else { many }))
        .collect();
    let total = format!("{} metric{}", s.total, plural(s.total));
    if parts.is_empty() {
        total
    } else {
        format!("{total}: {}", parts.join(", "))
    }
}

/// `2 failing, 1 warned (low confidence)`, or nothing.
fn gate_counts(gate: &Gate) -> String {
    let mut parts = Vec::new();
    if !gate.failing.is_empty() {
        parts.push(format!("{} failing", gate.failing.len()));
    }
    if !gate.warned.is_empty() {
        parts.push(format!("{} warned (low confidence)", gate.warned.len()));
    }
    parts.join(", ")
}

/// `fail-on: regression, low-confidence: warn; 1 metric overrides this`
fn gate_policy(gate: &Gate) -> String {
    let mut s = format!(
        "fail-on: {}, low-confidence: {}",
        word(&gate.fail_on),
        word(&gate.low_confidence)
    );
    match gate.overrides.len() {
        0 => {}
        1 => s.push_str("; 1 metric overrides this"),
        n => s.push_str(&format!("; {n} metrics override this")),
    }
    s
}

/// What a result does to the gate.
fn gate_cell(gate: &Gate, key: &MetricKey) -> &'static str {
    if gate.failing.contains(key) {
        "FAIL"
    } else if gate.warned.contains(key) {
        "warn"
    } else {
        "-"
    }
}

/// How many false regressions chance alone may produce: each test on
/// unchanged code comes out significantly worse at most alpha / 2 of the time.
/// Shown once that reaches one and there is a high-confidence regression to
/// doubt; r8n does not correct p-values for the number of tests.
fn multiple_tests_hint(report: &Report) -> Option<String> {
    let alphas: Vec<f64> = report
        .results
        .iter()
        .filter_map(|r| r.test.map(|t| t.alpha))
        .collect();
    let by_chance = alphas.iter().sum::<f64>() / 2.0;
    let doubtful = report
        .results
        .iter()
        .any(|r| r.status == Status::Regression && r.confidence == Confidence::High);
    (doubtful && by_chance >= 1.0).then(|| {
        format!(
            "{} metrics were tested and p-values are not corrected for that: up to about {by_chance:.0} \
             could look significantly worse by chance (fewer after the threshold). Measure again to confirm a regression.",
            alphas.len()
        )
    })
}

fn summary_cell(s: Option<&Summary>, unit: &str) -> String {
    match s {
        Some(s) => format!("{} {}", num(s.median), printable(unit)),
        None => "-".to_string(),
    }
}

/// The report names only the baseline's unit, so on a mismatch the current
/// value must not be shown with it (the note gives both units).
fn current_cell(r: &MetricComparison) -> String {
    let mismatch = r.notes.iter().any(|n| n.code == NoteCode::UnitMismatch);
    let unit = if mismatch { "(other unit)" } else { &r.unit };
    summary_cell(r.current.as_ref(), unit)
}

fn change_cell(change: Option<Change>, unit: &str) -> String {
    match change {
        Some(c) => match c.relative {
            Some(rel) => format!("{:+.2}%", rel * 100.0),
            None => amount(c.absolute, unit, true),
        },
        None => "-".to_string(),
    }
}

fn threshold_cell(r: &MetricComparison) -> String {
    match r.threshold {
        // Six decimals hide the binary noise of 0.07 * 100.
        Threshold::Relative { value, .. } => {
            let s = format!("{:.6}", value * 100.0);
            format!("{}%", s.trim_end_matches('0').trim_end_matches('.'))
        }
        Threshold::Absolute { value } => amount(value, &r.unit, false),
    }
}

fn amount(x: f64, unit: &str, sign: bool) -> String {
    let plus = if sign && x > 0.0 { "+" } else { "" };
    format!("{plus}{} {}", num(x), printable(unit))
}

fn confidence_cell(c: Confidence) -> String {
    match c {
        Confidence::None => "-".to_string(),
        c => word(&c),
    }
}

fn p_cell(r: &MetricComparison) -> String {
    match r.test {
        Some(t) if t.p_value < 0.0001 => format!("{:.1e}", t.p_value),
        Some(t) => format!("{:.4}", t.p_value),
        None => "-".to_string(),
    }
}

/// Four significant digits, no unit conversion. Scientific notation only where
/// plain digits would be unreadable.
fn num(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return format!("{x}");
    }
    let magnitude = x.abs().log10().floor() as i32;
    if !(-6..15).contains(&magnitude) {
        return format!("{x:.3e}");
    }
    let decimals = usize::try_from(3 - magnitude).unwrap_or(0);
    format!("{x:.decimals$}")
}

/// The serde spelling of an enum value, so every format uses the same words.
fn word<T: serde::Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        _ => String::new(),
    }
}

/// Names come from result files, which may come from anyone's pull request:
/// no line breaks, no terminal escape sequences.
pub fn printable(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::num;

    #[test]
    fn four_significant_digits() {
        assert_eq!(num(182.06), "182.1");
        assert_eq!(num(1520.0), "1520");
        assert_eq!(num(182_340.5), "182340");
        assert_eq!(num(0.012_345), "0.01235");
        assert_eq!(num(-0.17), "-0.1700");
        assert_eq!(num(0.0), "0");
        assert_eq!(num(-1.7e308), "-1.700e308");
        assert_eq!(num(1.5e-9), "1.500e-9");
    }
}
