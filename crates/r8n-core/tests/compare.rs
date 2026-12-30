//! The decision table (docs/03-analysis.md §7), one test per branch, plus comparability, gate and report contract checks.
//! Every report produced here is also validated against report.v1.json.

use r8n_core::report::{
    ComparabilityStatus, Confidence, MetricComparison, NoteCode, Statistical, Status,
};
use r8n_core::{
    Direction, FailOn, GatePolicy, LowConfidence, MetricKey, MetricRule, Policy, REPORT_SCHEMA_V1,
    Report, Run, Threshold, compare, evaluate_gate, parse_run,
};

const ENV: &str = r#"{"os": "linux", "arch": "x86_64", "cpu": "EPYC"}"#;

fn run_with_env(env: &str, measurements: &[String]) -> Run {
    let json = format!(
        r#"{{"schema_version": 1, "environment": {env}, "measurements": [{}]}}"#,
        measurements.join(",")
    );
    parse_run(&json).unwrap().run
}

fn run(measurements: &[String]) -> Run {
    run_with_env(ENV, measurements)
}

/// A measurement of benchmark `b`, metric `m`.
fn m(unit: &str, direction: Option<&str>, samples: &[f64]) -> String {
    named("b", unit, direction, samples)
}

fn named(benchmark: &str, unit: &str, direction: Option<&str>, samples: &[f64]) -> String {
    let direction = direction.map_or("null".to_string(), |d| format!("\"{d}\""));
    format!(
        r#"{{"benchmark": "{benchmark}", "metric": "m", "unit": "{unit}", "direction": {direction}, "samples": {samples:?}}}"#
    )
}

const LOWER: Option<&str> = Some("lower_is_better");
const HIGHER: Option<&str> = Some("higher_is_better");

fn check_schema(report: &Report) {
    let schema: serde_json::Value = serde_json::from_str(REPORT_SCHEMA_V1).unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let value = serde_json::to_value(report).unwrap();
    let errors: Vec<String> = validator
        .iter_errors(&value)
        .map(|e| format!("{e} at {}", e.instance_path()))
        .collect();
    assert!(
        errors.is_empty(),
        "report breaks report.v1.json: {errors:?}"
    );
}

fn compare_with(baseline: &Run, current: &Run, policy: &Policy) -> Report {
    let report = compare(baseline, current, policy);
    check_schema(&report);
    report
}

/// Compare single-measurement runs with the default policy; return the result.
fn judge(baseline: String, current: String) -> MetricComparison {
    judge_with(baseline, current, &Policy::default())
}

fn judge_with(baseline: String, current: String, policy: &Policy) -> MetricComparison {
    let report = compare_with(&run(&[baseline]), &run(&[current]), policy);
    assert_eq!(report.results.len(), 1);
    report.results.into_iter().next().unwrap()
}

fn codes(r: &MetricComparison) -> Vec<NoteCode> {
    r.notes.iter().map(|n| n.code).collect()
}

fn absolute(value: f64) -> Policy {
    let mut p = Policy::default();
    p.defaults.threshold = Threshold::Absolute { value };
    p
}

const FIVE: [f64; 5] = [100.0, 100.0, 100.0, 100.0, 100.0];
const FIVE_SLOW: [f64; 5] = [110.0, 110.0, 110.0, 110.0, 110.0];

// ---- verdicts -------------------------------------------------------------

#[test]
fn regression_lower_is_better() {
    let r = judge(m("ms", LOWER, &FIVE), m("ms", LOWER, &FIVE_SLOW));
    assert_eq!(r.status, Status::Regression);
    assert_eq!(r.confidence, Confidence::High);
    assert_eq!(r.evidence.statistical, Statistical::Significant);
    assert_eq!(r.evidence.environment, ComparabilityStatus::Same);
    assert!(r.notes.is_empty());
    let change = r.change.unwrap();
    assert_eq!((change.absolute, change.relative), (10.0, Some(0.1)));
}

#[test]
fn same_change_is_improvement_when_higher_is_better() {
    let r = judge(m("ops", HIGHER, &FIVE), m("ops", HIGHER, &FIVE_SLOW));
    assert_eq!(r.status, Status::Improvement);
    assert_eq!(r.confidence, Confidence::High);
}

#[test]
fn below_threshold_is_unchanged() {
    let r = judge(m("ms", LOWER, &[100.0]), m("ms", LOWER, &[104.9]));
    assert_eq!(r.status, Status::Unchanged);
    assert_eq!(r.confidence, Confidence::None);
    assert!(r.notes.is_empty());
}

#[test]
fn exactly_at_threshold_counts_as_a_change() {
    // 5% of 100 is exactly representable: 105 − 100 = 5, 5 / 100 = 0.05.
    let r = judge(m("ms", LOWER, &[100.0]), m("ms", LOWER, &[105.0]));
    assert_eq!(r.change.unwrap().relative, Some(0.05));
    assert_eq!(r.status, Status::Regression);
}

#[test]
fn no_change_is_unchanged_even_with_zero_threshold() {
    let mut p = Policy::default();
    p.defaults.threshold = Threshold::Relative {
        value: 0.0,
        min_abs_change: None,
    };
    let r = judge_with(m("ms", LOWER, &[100.0]), m("ms", LOWER, &[100.0]), &p);
    assert_eq!(r.status, Status::Unchanged);
}

#[test]
fn min_abs_change_suppresses_tiny_changes() {
    let mut p = Policy::default();
    p.defaults.threshold = Threshold::Relative {
        value: 0.05,
        min_abs_change: Some(1.0),
    };
    // +50% but only 0.5 MB: below the noise floor.
    let r = judge_with(m("MB", LOWER, &[1.0]), m("MB", LOWER, &[1.5]), &p);
    assert_eq!(r.status, Status::Unchanged);
    let r = judge_with(m("MB", LOWER, &[1.0]), m("MB", LOWER, &[2.0]), &p);
    assert_eq!(r.status, Status::Regression);
}

#[test]
fn median_not_mean_decides() {
    // One outlier moves the mean by 20% but not the median.
    let r = judge(
        m("ms", LOWER, &[100.0, 100.0, 100.0, 100.0, 100.0]),
        m("ms", LOWER, &[100.0, 100.0, 100.0, 100.0, 200.0]),
    );
    assert_eq!(r.status, Status::Unchanged);
    assert_eq!(r.current.unwrap().mean, 120.0);
}

// ---- the statistical test ---------------------------------------------------

/// Overlapping sets whose medians differ by 10%: 8 of the 25 pairs are
/// reversed, p = 0.42.
const NOISY: [f64; 5] = [90.0, 95.0, 100.0, 113.0, 118.0];
const NOISY_SLOW: [f64; 5] = [96.0, 105.0, 110.0, 115.0, 120.0];

#[test]
fn large_but_not_significant_is_inconclusive() {
    let r = judge(m("ms", LOWER, &NOISY), m("ms", LOWER, &NOISY_SLOW));
    assert_eq!(r.status, Status::Inconclusive);
    assert_eq!(r.confidence, Confidence::None);
    assert_eq!(r.evidence.statistical, Statistical::NotSignificant);
    let t = r.test.unwrap();
    assert!(t.p_value >= t.alpha);
    assert!(!codes(&r).contains(&NoteCode::InsufficientSamples));
}

#[test]
fn significant_but_small_is_unchanged() {
    // Fully separated, but only +1%: the threshold still has to be met.
    let r = judge(
        m("ms", LOWER, &[100.0, 100.1, 100.2, 100.3, 100.4]),
        m("ms", LOWER, &[101.0, 101.1, 101.2, 101.3, 101.4]),
    );
    assert_eq!(r.status, Status::Unchanged);
    assert_eq!(r.confidence, Confidence::None);
    assert_eq!(r.evidence.statistical, Statistical::Significant);
    assert_eq!(r.test.unwrap().u, 25.0, "every current sample is larger");
}

#[test]
fn alpha_decides_significance_strictly() {
    let base = [100.0, 101.0, 102.0, 103.0, 104.0];
    let slow = [120.0, 121.0, 122.0, 123.0, 124.0];
    let with_alpha = |alpha| {
        let mut p = Policy::default();
        p.defaults.alpha = alpha;
        judge_with(m("ms", LOWER, &base), m("ms", LOWER, &slow), &p)
    };
    // p = 2/252 ≈ 0.0079, the smallest 5 against 5 can give.
    let r = with_alpha(0.008);
    assert_eq!(
        (r.status, r.confidence),
        (Status::Regression, Confidence::High)
    );
    // At or below that p nothing could be significant, so nothing is tested.
    for alpha in [2.0 / 252.0, 0.001] {
        let r = with_alpha(alpha);
        assert_eq!(
            (r.status, r.confidence),
            (Status::Regression, Confidence::Low)
        );
        assert_eq!(r.test, None);
        assert_eq!(codes(&r), vec![NoteCode::InsufficientSamples]);
        assert!(r.notes[0].message.contains("too few for p <"));
    }
}

#[test]
fn a_test_that_cannot_succeed_does_not_hide_a_regression() {
    // 3 against 3 never gets below p = 0.1. With identical values on each
    // side the normal approximation would even claim p = 0.047.
    let mut p = Policy::default();
    p.defaults.min_samples = 3;
    let r = judge_with(m("ms", LOWER, &[100.0; 3]), m("ms", LOWER, &[200.0; 3]), &p);
    assert_eq!(r.status, Status::Regression);
    assert_eq!(r.confidence, Confidence::Low);
    assert_eq!(r.evidence.statistical, Statistical::NotTested);
}

#[test]
fn median_and_test_pointing_apart_is_inconclusive() {
    // Median +6%, yet most current samples are below most baseline ones.
    let mix = |a: f64, na: usize, b: f64, nb: usize| [vec![a; na], vec![b; nb]].concat();
    let r = judge(
        m("ms", LOWER, &mix(100.0, 11, 200.0, 9)),
        m("ms", LOWER, &mix(50.0, 9, 106.0, 11)),
    );
    assert!(r.change.unwrap().relative.unwrap() > 0.05);
    assert_eq!(r.evidence.statistical, Statistical::Significant);
    assert_eq!(r.status, Status::Inconclusive);
    assert!(codes(&r).contains(&NoteCode::MedianTestDisagree));
}

// ---- negative values and zero ---------------------------------------------

#[test]
fn negative_metric_uses_absolute_baseline_as_denominator() {
    // Worst slack −0.02 ns → −0.17 ns: higher is better, so this got worse.
    let r = judge(m("ns", HIGHER, &[-0.02]), m("ns", HIGHER, &[-0.17]));
    let change = r.change.unwrap();
    assert!((change.absolute - -0.15).abs() < 1e-12);
    assert!(
        (change.relative.unwrap() - -7.5).abs() < 1e-9,
        "sign follows the value"
    );
    assert_eq!(r.status, Status::Regression);
}

#[test]
fn sign_change_warns_that_relative_change_is_unstable() {
    let r = judge(m("ns", HIGHER, &[-0.02]), m("ns", HIGHER, &[0.03]));
    assert_eq!(r.status, Status::Improvement);
    assert!(codes(&r).contains(&NoteCode::UnstableRelativeChange));
}

#[test]
fn baseline_spanning_zero_warns() {
    let r = judge(
        m("ns", HIGHER, &[-0.1, 0.0, 0.2]),
        m("ns", HIGHER, &[0.2, 0.3, 0.4]),
    );
    assert!(codes(&r).contains(&NoteCode::UnstableRelativeChange));
}

#[test]
fn zero_baseline_with_relative_threshold_is_invalid() {
    let r = judge(m("count", LOWER, &[0.0]), m("count", LOWER, &[3.0]));
    assert_eq!(r.status, Status::Invalid);
    assert_eq!(codes(&r), vec![NoteCode::ZeroBaseline]);
    let change = r.change.unwrap();
    assert_eq!(
        (change.absolute, change.relative),
        (3.0, None),
        "change is still reported"
    );
}

#[test]
fn zero_baseline_with_absolute_threshold_is_judged() {
    let p = absolute(2.0);
    let r = judge_with(m("count", LOWER, &[0.0]), m("count", LOWER, &[3.0]), &p);
    assert_eq!(r.status, Status::Regression);
    let r = judge_with(m("count", LOWER, &[0.0]), m("count", LOWER, &[1.0]), &p);
    assert_eq!(r.status, Status::Unchanged);
}

#[test]
fn absolute_threshold_ignores_relative_size() {
    // +100% relative, but only 0.01 absolute against a 0.05 threshold.
    let r = judge_with(
        m("ns", HIGHER, &[0.01]),
        m("ns", HIGHER, &[0.02]),
        &absolute(0.05),
    );
    assert_eq!(r.status, Status::Unchanged);
    assert!(!codes(&r).contains(&NoteCode::UnstableRelativeChange));
}

#[test]
fn overflowing_difference_is_invalid() {
    let r = judge(m("x", LOWER, &[-1.7e308]), m("x", LOWER, &[1.7e308]));
    assert_eq!(r.status, Status::Invalid);
    assert_eq!(codes(&r), vec![NoteCode::NumericOverflow]);
}

// ---- refusing to guess ----------------------------------------------------

#[test]
fn unit_mismatch_is_invalid_and_not_subtracted() {
    let r = judge(m("ms", LOWER, &[100.0]), m("s", LOWER, &[0.1]));
    assert_eq!(r.status, Status::Invalid);
    assert_eq!(codes(&r), vec![NoteCode::UnitMismatch]);
    assert_eq!(r.change, None);
    assert!(r.baseline.is_some() && r.current.is_some());
}

#[test]
fn missing_direction_is_invalid_but_reports_change() {
    let r = judge(m("ms", None, &[100.0]), m("ms", None, &[150.0]));
    assert_eq!(r.status, Status::Invalid);
    assert_eq!(codes(&r), vec![NoteCode::MissingDirection]);
    assert_eq!(r.direction, None);
    assert_eq!(r.change.unwrap().absolute, 50.0);
}

#[test]
fn direction_from_one_side_is_used() {
    let r = judge(m("ms", None, &[100.0]), m("ms", LOWER, &[150.0]));
    assert_eq!(r.status, Status::Regression);
    let r = judge(m("ms", HIGHER, &[100.0]), m("ms", None, &[150.0]));
    assert_eq!(r.status, Status::Improvement);
}

#[test]
fn conflicting_directions_are_invalid() {
    let r = judge(m("ms", LOWER, &[100.0]), m("ms", HIGHER, &[150.0]));
    assert_eq!(r.status, Status::Invalid);
    assert_eq!(codes(&r), vec![NoteCode::DirectionMismatch]);
    assert_eq!(r.direction, None);
}

// ---- samples ----------------------------------------------------------------

#[test]
fn single_sample_is_judged_with_low_confidence() {
    let r = judge(m("MB", LOWER, &[80.0]), m("MB", LOWER, &[90.0]));
    assert_eq!(r.status, Status::Regression);
    assert_eq!(r.confidence, Confidence::Low);
    assert_eq!(codes(&r), vec![NoteCode::InsufficientSamples]);
    assert!(
        r.notes[0]
            .message
            .starts_with("1 baseline and 1 current samples")
    );
    assert_eq!(r.baseline.unwrap().stddev, None);
}

#[test]
fn min_samples_must_hold_on_both_sides() {
    let r = judge(
        m("ms", LOWER, &FIVE),
        m("ms", LOWER, &[110.0, 110.0, 110.0, 110.0]),
    );
    assert_eq!(codes(&r), vec![NoteCode::InsufficientSamples]);
}

#[test]
fn high_variance_is_noted_without_changing_status() {
    // cv ≈ 7.9% > half of 5%.
    let noisy = [90.0, 100.0, 110.0, 95.0, 105.0];
    let r = judge(m("ms", LOWER, &noisy), m("ms", LOWER, &noisy));
    assert_eq!(r.status, Status::Unchanged);
    assert_eq!(
        codes(&r),
        vec![NoteCode::HighVariance, NoteCode::HighVariance]
    );
    assert!(
        r.notes[0].message.starts_with("baseline cv 7.9%"),
        "{}",
        r.notes[0].message
    );
}

#[test]
fn hand_built_run_with_empty_samples_is_invalid_not_a_panic() {
    let mut current = run(&[m("ms", LOWER, &[1.0])]);
    current.measurements[0].samples.clear();
    let report = compare_with(
        &run(&[m("ms", LOWER, &[1.0])]),
        &current,
        &Policy::default(),
    );
    assert_eq!(report.results[0].status, Status::Invalid);
    assert_eq!(codes(&report.results[0]), vec![NoteCode::NoSamples]);
}

#[test]
fn compare_does_not_reorder_samples() {
    let baseline = run(&[m("ms", LOWER, &[3.0, 1.0, 2.0])]);
    let before = baseline.clone();
    compare(&baseline, &baseline, &Policy::default());
    assert_eq!(baseline, before);
}

// ---- matching and determinism ---------------------------------------------

#[test]
fn missing_and_new() {
    let baseline = run(&[
        named("old", "ms", LOWER, &[1.0]),
        named("both", "ms", LOWER, &[1.0]),
    ]);
    let current = run(&[
        named("both", "ms", LOWER, &[1.0]),
        named("added", "ms", None, &[2.0]),
    ]);
    let report = compare_with(&baseline, &current, &Policy::default());
    let statuses: Vec<(&str, Status)> = report
        .results
        .iter()
        .map(|r| (r.key.benchmark.as_str(), r.status))
        .collect();
    assert_eq!(
        statuses,
        vec![
            ("added", Status::New),
            ("both", Status::Unchanged),
            ("old", Status::Missing)
        ],
        "sorted by key"
    );
    let added = &report.results[0];
    assert!(added.baseline.is_none() && added.current.is_some() && added.change.is_none());
    assert_eq!(report.summary.total, 3);
    assert!(report.gate.passed, "missing and new do not fail the gate");
}

#[test]
fn file_order_does_not_change_the_report() {
    let a = named("a", "ms", LOWER, &[1.0, 2.0]);
    let b = named("b", "ms", HIGHER, &[5.0]);
    let c = named("c", "ms", LOWER, &[9.0]);
    let r1 = compare(
        &run(&[a.clone(), b.clone(), c.clone()]),
        &run(&[c.clone(), b.clone()]),
        &Policy::default(),
    );
    let r2 = compare(
        &run(&[c.clone(), a.clone(), b.clone()]),
        &run(&[b, c]),
        &Policy::default(),
    );
    assert_eq!(
        serde_json::to_string(&r1).unwrap(),
        serde_json::to_string(&r2).unwrap()
    );
}

// ---- per-metric rules -------------------------------------------------------

fn with_rule(rule: MetricRule) -> Policy {
    Policy {
        metrics: vec![rule],
        ..Policy::default()
    }
}

#[test]
fn defaults_are_the_confirmed_ones() {
    let p = Policy::default();
    assert_eq!(
        p.defaults.threshold,
        Threshold::Relative {
            value: 0.05,
            min_abs_change: None
        }
    );
    assert_eq!((p.defaults.min_samples, p.defaults.alpha), (5, 0.05));
    assert_eq!(p.gate.fail_on, FailOn::Regression);
    assert_eq!(p.gate.low_confidence, LowConfidence::Warn);
}

#[test]
fn a_single_sample_metric_can_block_without_gaining_confidence() {
    let baseline = run(&[
        named("binary", "B", LOWER, &[1000.0]),
        named("other", "ms", LOWER, &[1000.0]),
    ]);
    let current = run(&[
        named("binary", "B", LOWER, &[1100.0]),
        named("other", "ms", LOWER, &[1100.0]),
    ]);
    let plain = compare_with(&baseline, &current, &Policy::default());
    assert!(plain.gate.passed && plain.gate.warned.len() == 2);

    let policy = with_rule(MetricRule {
        benchmark: "binary".into(),
        low_confidence: Some(LowConfidence::Fail),
        ..MetricRule::default()
    });
    let report = compare_with(&baseline, &current, &policy);
    assert_eq!(report.results, plain.results, "the verdict is untouched");
    assert_eq!(report.results[0].confidence, Confidence::Low);
    assert_eq!(
        report.results[0].evidence.statistical,
        Statistical::NotTested
    );
    assert!(!report.gate.passed);
    assert_eq!(report.gate.failing[0].benchmark, "binary");
    assert_eq!(report.gate.warned[0].benchmark, "other");
    assert_eq!(report.gate.low_confidence, LowConfidence::Warn);
    assert_eq!(report.gate.overrides.len(), 1);
}

#[test]
fn policy_direction_beats_the_files_and_says_so() {
    let policy = with_rule(MetricRule {
        direction: Some(Direction::HigherIsBetter),
        ..MetricRule::default()
    });
    // Missing in the files: filled in silently.
    let r = judge_with(m("x", None, &[100.0]), m("x", None, &[150.0]), &policy);
    assert_eq!(r.status, Status::Improvement);
    assert!(!codes(&r).contains(&NoteCode::DirectionOverridden));
    // Contradicted by one file, even when the files contradict each other.
    let r = judge_with(m("x", LOWER, &[100.0]), m("x", HIGHER, &[150.0]), &policy);
    assert_eq!(r.status, Status::Improvement);
    assert_eq!(r.direction, Some(Direction::HigherIsBetter));
    assert_eq!(
        codes(&r),
        vec![NoteCode::DirectionOverridden, NoteCode::InsufficientSamples]
    );
}

#[test]
fn ignored_metrics_are_listed_but_never_judged() {
    let policy = with_rule(MetricRule {
        ignore: Some(true),
        ..MetricRule::default()
    });
    // Regressed, incomparable units, missing and new: all just ignored.
    let report = compare_with(
        &run(&[
            named("a", "ms", LOWER, &FIVE),
            named("b", "ms", LOWER, &FIVE),
            named("gone", "ms", LOWER, &FIVE),
        ]),
        &run(&[
            named("a", "ms", LOWER, &FIVE_SLOW),
            named("b", "s", LOWER, &FIVE),
            named("new", "ms", LOWER, &FIVE),
        ]),
        &policy,
    );
    assert_eq!((report.summary.ignored, report.summary.total), (4, 4));
    assert!(report.gate.passed);
    assert!(report.results[0].current.is_some());
}

// ---- the threshold boundary -------------------------------------------------

/// A number of thousandths written as a decimal, the way a file would.
fn decimal(thousandths: u64) -> f64 {
    format!("{}.{:03}", thousandths / 1000, thousandths % 1000)
        .parse()
        .unwrap()
}

fn status_of(baseline: f64, current: f64, policy: &Policy) -> Status {
    let run = |x: f64| {
        let mut r = run(&[m("ms", LOWER, &[1.0])]);
        r.measurements[0].samples = vec![x];
        r
    };
    compare(&run(baseline), &run(current), policy).results[0].status
}

#[test]
fn a_change_equal_to_the_threshold_on_paper_always_reaches_it() {
    let policy = Policy::default();
    let mut naive_misses = 0;
    for k in 1..=5000_u64 {
        // k/10 ± exactly 5%, in thousandths: every value is a short decimal.
        let (b, up, down) = (100 * k, 105 * k, 95 * k);
        let (base, higher, lower) = (decimal(b), decimal(up), decimal(down));
        assert_eq!(
            status_of(base, higher, &policy),
            Status::Regression,
            "{base}"
        );
        assert_eq!(
            status_of(base, lower, &policy),
            Status::Improvement,
            "{base}"
        );
        naive_misses += usize::from((higher - base) / base < 0.05);
        // One unit in the last decimal place short of 5% is still short.
        assert_eq!(
            status_of(base, decimal(up - 1), &policy),
            Status::Unchanged,
            "{base}"
        );
        assert_eq!(
            status_of(base, decimal(down + 1), &policy),
            Status::Unchanged,
            "{base}"
        );
    }
    assert!(naive_misses > 1000, "the rule matters: {naive_misses}");
}

#[test]
fn absolute_thresholds_follow_the_same_rule() {
    // 0.3 − 0.2 computes as 0.09999999999999998.
    assert_eq!(status_of(0.2, 0.3, &absolute(0.1)), Status::Regression);
    assert_eq!(
        status_of(0.2, 0.299_999_999, &absolute(0.1)),
        Status::Unchanged
    );
    // min_abs_change too: +50%, and 0.1 on paper.
    let floor = |min_abs_change| {
        with_rule(MetricRule {
            min_abs_change: Some(min_abs_change),
            ..MetricRule::default()
        })
    };
    assert_eq!(status_of(0.2, 0.3, &floor(0.1)), Status::Regression);
    assert_eq!(
        status_of(0.2, 0.3, &floor(0.100_000_001)),
        Status::Unchanged
    );
}

#[test]
fn boundary_allowance_scales_with_the_values() {
    // The same relative situation at very different magnitudes.
    for scale in [1e-12, 1.0, 1e12] {
        let p = Policy::default();
        assert_eq!(
            status_of(182.1 * scale, 191.205 * scale, &p),
            Status::Regression,
            "{scale}"
        );
        assert_eq!(
            status_of(182.1 * scale, 191.204_999_999_9 * scale, &p),
            Status::Unchanged,
            "{scale}"
        );
    }
}

// ---- environment ------------------------------------------------------------

#[test]
fn different_environment_caps_confidence_and_says_why() {
    let baseline = run_with_env(ENV, &[m("ms", LOWER, &FIVE)]);
    let current = run_with_env(
        r#"{"os": "linux", "arch": "x86_64", "cpu": "Xeon", "rustc": "1.94"}"#,
        &[m("ms", LOWER, &FIVE_SLOW)],
    );
    let report = compare_with(&baseline, &current, &Policy::default());
    let c = &report.comparability;
    assert_eq!(c.status, ComparabilityStatus::Differs);
    assert_eq!(c.differences.len(), 1);
    assert_eq!(
        (
            c.differences[0].key.as_str(),
            c.differences[0].current.as_str()
        ),
        ("cpu", "Xeon")
    );
    assert!(
        c.unchecked.is_empty() && c.other_differences.is_empty(),
        "rustc is only on one side"
    );

    let r = &report.results[0];
    assert_eq!(r.confidence, Confidence::Low);
    assert_eq!(r.evidence.environment, ComparabilityStatus::Differs);
    assert_eq!(
        r.evidence.statistical,
        Statistical::Significant,
        "the two doubts stay separate"
    );
    assert_eq!(codes(r), vec![NoteCode::EnvironmentDiffers]);
}

#[test]
fn missing_environment_keys_are_unknown() {
    let baseline = run_with_env(r#"{"os": "linux"}"#, &[m("ms", LOWER, &[1.0])]);
    let current = run_with_env(
        r#"{"os": "linux", "cpu": "EPYC"}"#,
        &[m("ms", LOWER, &[1.0])],
    );
    let report = compare_with(&baseline, &current, &Policy::default());
    assert_eq!(report.comparability.status, ComparabilityStatus::Unknown);
    assert_eq!(report.comparability.unchecked, vec!["arch", "cpu"]);
}

#[test]
fn other_keys_differ_only_informationally() {
    let baseline = run_with_env(
        r#"{"os": "l", "arch": "a", "cpu": "c", "rustc": "1.93"}"#,
        &[m("ms", LOWER, &[1.0])],
    );
    let current = run_with_env(
        r#"{"os": "l", "arch": "a", "cpu": "c", "rustc": "1.94"}"#,
        &[m("ms", LOWER, &[1.0])],
    );
    let report = compare_with(&baseline, &current, &Policy::default());
    assert_eq!(report.comparability.status, ComparabilityStatus::Same);
    assert_eq!(report.comparability.other_differences[0].key, "rustc");
}

#[test]
fn must_match_is_extensible() {
    let mut p = Policy::default();
    p.env_must_match.push("gpu".to_string());
    let baseline = run_with_env(
        r#"{"os": "l", "arch": "a", "cpu": "c", "gpu": "A100"}"#,
        &[m("ms", LOWER, &[1.0])],
    );
    let current = run_with_env(
        r#"{"os": "l", "arch": "a", "cpu": "c", "gpu": "H100"}"#,
        &[m("ms", LOWER, &[1.0])],
    );
    let report = compare_with(&baseline, &current, &p);
    assert_eq!(report.comparability.status, ComparabilityStatus::Differs);
    assert_eq!(
        report.comparability.must_match,
        vec!["os", "arch", "cpu", "gpu"]
    );
}

// ---- gate -----------------------------------------------------------------

fn gate_policy(fail_on: FailOn, low_confidence: LowConfidence) -> Policy {
    Policy {
        gate: GatePolicy {
            fail_on,
            low_confidence,
        },
        ..Policy::default()
    }
}

fn gate_case(fail_on: FailOn, low_confidence: LowConfidence) -> (bool, usize, usize) {
    let report = compare(
        &run(&[m("ms", LOWER, &[100.0])]),
        &run(&[m("ms", LOWER, &[110.0])]),
        &Policy::default(),
    );
    let gate = evaluate_gate(&report.results, &gate_policy(fail_on, low_confidence));
    (gate.passed, gate.failing.len(), gate.warned.len())
}

#[test]
fn gate_policy_matrix_for_a_low_confidence_regression() {
    assert_eq!(
        gate_case(FailOn::Regression, LowConfidence::Fail),
        (false, 1, 0)
    );
    assert_eq!(
        gate_case(FailOn::Regression, LowConfidence::Warn),
        (true, 0, 1)
    );
    assert_eq!(
        gate_case(FailOn::Inconclusive, LowConfidence::Fail),
        (false, 1, 0)
    );
    assert_eq!(gate_case(FailOn::Never, LowConfidence::Fail), (true, 0, 0));
}

#[test]
fn gate_never_changes_verdicts() {
    let fail = gate_policy(FailOn::Regression, LowConfidence::Fail);
    let warn = gate_policy(FailOn::Regression, LowConfidence::Warn);
    let baseline = run(&[m("ms", LOWER, &[100.0])]);
    let current = run(&[m("ms", LOWER, &[110.0])]);
    let a = compare(&baseline, &current, &fail);
    let b = compare(&baseline, &current, &warn);
    assert_eq!(a.results, b.results);
    assert_ne!(a.gate, b.gate);
    assert_eq!(
        b.gate.warned,
        vec![MetricKey {
            benchmark: "b".into(),
            metric: "m".into()
        }]
    );
}

#[test]
fn fail_on_inconclusive_only_counts_the_worse_direction() {
    let report = compare_with(
        &run(&[
            named("slower", "ms", LOWER, &NOISY),
            named("faster", "ms", LOWER, &NOISY_SLOW),
        ]),
        &run(&[
            named("slower", "ms", LOWER, &NOISY_SLOW),
            named("faster", "ms", LOWER, &NOISY),
        ]),
        &Policy::default(),
    );
    assert_eq!(report.summary.inconclusive, 2);
    let results = report.results;
    let policy = gate_policy(FailOn::Inconclusive, LowConfidence::Warn);
    let gate = evaluate_gate(&results, &policy);
    assert_eq!(
        gate.failing
            .iter()
            .map(|k| k.benchmark.as_str())
            .collect::<Vec<_>>(),
        vec!["slower"]
    );
    assert!(evaluate_gate(&results, &Policy::default()).passed);
}

#[test]
fn invalid_results_do_not_fail_the_gate() {
    let report = compare_with(
        &run(&[m("ms", None, &[1.0])]),
        &run(&[m("ms", None, &[9.0])]),
        &Policy::default(),
    );
    assert_eq!(report.summary.invalid, 1);
    assert!(report.gate.passed);
}

// ---- report contract -------------------------------------------------------

#[test]
fn report_json_shape() {
    let report = compare(
        &run(&[m("ms", LOWER, &[100.0])]),
        &run(&[m("ms", LOWER, &[110.0])]),
        &gate_policy(FailOn::Regression, LowConfidence::Fail),
    );
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["report_version"], 1);
    let r = &json["results"][0];
    assert_eq!(r["benchmark"], "b", "key is flattened into the result");
    assert_eq!(r["status"], "regression");
    assert_eq!(r["confidence"], "low");
    assert_eq!(
        r["evidence"],
        serde_json::json!({"statistical": "not_tested", "environment": "same"})
    );
    assert_eq!(
        r["threshold"],
        serde_json::json!({"kind": "relative", "value": 0.05, "min_abs_change": null})
    );
    assert_eq!(r["notes"][0]["code"], "insufficient_samples");
    assert_eq!(r["baseline"]["stddev"], serde_json::Value::Null);
    assert_eq!(
        json["gate"]["failing"],
        serde_json::json!([{"benchmark": "b", "metric": "m"}])
    );
}
