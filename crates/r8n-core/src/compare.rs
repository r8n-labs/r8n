//! `compare(baseline, current, policy) -> Report`: a pure, deterministic
//! function. It never fails: anything that cannot be judged becomes a result
//! with `status: invalid` and a note saying why (docs/03-analysis.md).

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{Direction, Measurement, MetricKey, Run};
use crate::policy::{FailOn, LowConfidence, Policy, Rule, Threshold};
use crate::report::{
    Change, Comparability, ComparabilityStatus, Confidence, Counts, EnvDifference, Evidence, Gate,
    GateOverride, MetricComparison, Note, NoteCode, REPORT_VERSION, Report, RunInfo, Statistical,
    Status, Test, TestName,
};
use crate::stats::{Summary, mann_whitney_u, min_attainable_p};

pub fn compare(baseline: &Run, current: &Run, policy: &Policy) -> Report {
    let comparability = comparability(
        &baseline.environment,
        &current.environment,
        &policy.env_must_match,
    );

    // Pair measurements by key. A BTreeMap gives a result order that depends
    // only on the keys. A `Run` from `parse_run` has unique keys; for one built
    // by hand that does not, the first measurement with a key wins.
    let mut pairs: BTreeMap<&MetricKey, (Option<&Measurement>, Option<&Measurement>)> =
        BTreeMap::new();
    for m in &baseline.measurements {
        pairs.entry(&m.key).or_default().0.get_or_insert(m);
    }
    for m in &current.measurements {
        pairs.entry(&m.key).or_default().1.get_or_insert(m);
    }

    let results: Vec<MetricComparison> = pairs
        .into_iter()
        .map(|(key, (b, c))| compare_metric(key, b, c, &policy.rule_for(key), comparability.status))
        .collect();

    Report {
        report_version: REPORT_VERSION,
        r8n_version: env!("CARGO_PKG_VERSION").to_string(),
        baseline: run_info(baseline),
        current: run_info(current),
        comparability,
        summary: Counts::of(&results),
        gate: evaluate_gate(&results, policy),
        results,
    }
}

/// Judge whether two environments are comparable on the `must_match` keys.
/// Values are compared as exact strings.
pub fn comparability(
    baseline: &BTreeMap<String, String>,
    current: &BTreeMap<String, String>,
    must_match: &[String],
) -> Comparability {
    let mut differences = Vec::new();
    let mut unchecked = Vec::new();
    let must: BTreeSet<&str> = must_match.iter().map(String::as_str).collect();
    let mut seen = BTreeSet::new();
    for key in must_match {
        if !seen.insert(key.as_str()) {
            continue;
        }
        match (baseline.get(key), current.get(key)) {
            (Some(b), Some(c)) if b != c => differences.push(EnvDifference {
                key: key.clone(),
                baseline: b.clone(),
                current: c.clone(),
            }),
            (Some(_), Some(_)) => {}
            _ => unchecked.push(key.clone()),
        }
    }
    let other_differences = baseline
        .iter()
        .filter(|(k, _)| !must.contains(k.as_str()))
        .filter_map(|(k, b)| match current.get(k) {
            Some(c) if c != b => Some(EnvDifference {
                key: k.clone(),
                baseline: b.clone(),
                current: c.clone(),
            }),
            _ => None,
        })
        .collect();
    let status = if !differences.is_empty() {
        ComparabilityStatus::Differs
    } else if !unchecked.is_empty() {
        ComparabilityStatus::Unknown
    } else {
        ComparabilityStatus::Same
    };
    Comparability {
        status,
        must_match: must_match.to_vec(),
        differences,
        unchecked,
        other_differences,
    }
}

/// Apply the gate policy to verdicts. Changing the policy changes only the
/// gate, never the verdicts. `missing` and `invalid` never fail it.
pub fn evaluate_gate(results: &[MetricComparison], policy: &Policy) -> Gate {
    let mut failing = Vec::new();
    let mut warned = Vec::new();
    let mut overrides = Vec::new();
    for r in results {
        let gate = policy.gate_for(&r.key);
        if gate != policy.gate {
            overrides.push(GateOverride {
                key: r.key.clone(),
                fail_on: gate.fail_on,
                low_confidence: gate.low_confidence,
            });
        }
        let candidate = match (gate.fail_on, r.status) {
            (FailOn::Never, _) => false,
            (_, Status::Regression) => true,
            (FailOn::Inconclusive, Status::Inconclusive) => match (r.direction, r.change) {
                (Some(d), Some(c)) => is_worse(d, c.absolute),
                _ => false,
            },
            _ => false,
        };
        if !candidate {
            continue;
        }
        if r.confidence == Confidence::Low && gate.low_confidence == LowConfidence::Warn {
            warned.push(r.key.clone());
        } else {
            failing.push(r.key.clone());
        }
    }
    Gate {
        fail_on: policy.gate.fail_on,
        low_confidence: policy.gate.low_confidence,
        passed: failing.is_empty(),
        failing,
        warned,
        overrides,
    }
}

/// Whether a change is at least `limit`, both in the metric's unit.
///
/// Decimal inputs are not exact in binary: 182.1 → 191.205 is +5% on paper but
/// computes as 4.999…%. A shortfall that rounding alone can explain therefore
/// counts as reaching the limit. The allowance is 4 ε of the larger median
/// (about 15 significant digits), far below what any benchmark resolves.
fn reaches(change: f64, limit: f64, larger_median: f64) -> bool {
    change.abs() + 4.0 * f64::EPSILON * larger_median >= limit
}

/// `high` needs both a significant test and comparable environments.
fn confidence(evidence: Evidence) -> Confidence {
    match (evidence.statistical, evidence.environment) {
        (Statistical::Significant, ComparabilityStatus::Same | ComparabilityStatus::Unknown) => {
            Confidence::High
        }
        _ => Confidence::Low,
    }
}

fn is_worse(direction: Direction, delta: f64) -> bool {
    match direction {
        Direction::LowerIsBetter => delta > 0.0,
        Direction::HigherIsBetter => delta < 0.0,
    }
}

fn run_info(run: &Run) -> RunInfo {
    RunInfo {
        revision: run.revision.clone(),
        branch: run.branch.clone(),
        timestamp: run.timestamp.clone(),
        environment: run.environment.clone(),
    }
}

fn note(code: NoteCode, message: impl Into<String>) -> Note {
    Note {
        code,
        message: message.into(),
    }
}

fn pct(x: f64) -> String {
    format!("{:.1}%", x * 100.0)
}

/// Run the test if the sample sizes allow a meaningful one: at least
/// `min_samples` on each side, and enough that p < alpha is attainable at all.
/// Without the second condition a rule like `min_samples: 3` would turn every
/// regression into `inconclusive`, however large.
fn run_test(baseline: &[f64], current: &[f64], rule: &Rule) -> Option<Test> {
    let (nb, nc) = (baseline.len(), current.len());
    if nb.min(nc) < rule.min_samples || min_attainable_p(nb, nc) >= rule.alpha {
        return None;
    }
    let r = mann_whitney_u(baseline, current)?;
    Some(Test {
        name: TestName::MannWhitneyU,
        method: r.method,
        u: r.u,
        p_value: r.p_value,
        alpha: rule.alpha,
    })
}

/// The decision table of docs/03-analysis.md §7. An early return before the
/// direction is known leaves `status: invalid` with one note.
fn compare_metric(
    key: &MetricKey,
    baseline: Option<&Measurement>,
    current: Option<&Measurement>,
    rule: &Rule,
    environment: ComparabilityStatus,
) -> MetricComparison {
    let mut r = MetricComparison {
        key: key.clone(),
        unit: String::new(),
        direction: None,
        status: Status::Invalid,
        confidence: Confidence::None,
        evidence: Evidence {
            statistical: Statistical::NotTested,
            environment,
        },
        baseline: None,
        current: None,
        change: None,
        threshold: rule.threshold,
        test: None,
        notes: Vec::new(),
    };

    if rule.ignore {
        let any = baseline.or(current);
        r.unit = any.map(|m| m.unit.clone()).unwrap_or_default();
        r.direction = rule.direction.or(any.and_then(|m| m.direction));
        r.baseline = baseline.and_then(|m| Summary::of(&m.samples));
        r.current = current.and_then(|m| Summary::of(&m.samples));
        r.status = Status::Ignored;
        return r;
    }

    let (b, c) = match (baseline, current) {
        (Some(b), Some(c)) => (b, c),
        (Some(only), None) | (None, Some(only)) => {
            r.unit = only.unit.clone();
            r.direction = rule.direction.or(only.direction);
            let summary = Summary::of(&only.samples);
            if baseline.is_some() {
                r.status = Status::Missing;
                r.baseline = summary;
            } else {
                r.status = Status::New;
                r.current = summary;
            }
            return r;
        }
        (None, None) => unreachable!("every key comes from at least one run"),
    };

    r.unit = b.unit.clone();
    r.baseline = Summary::of(&b.samples);
    r.current = Summary::of(&c.samples);
    let (Some(bs), Some(cs)) = (r.baseline.clone(), r.current.clone()) else {
        let side = if r.baseline.is_none() {
            "baseline"
        } else {
            "current"
        };
        r.notes.push(note(
            NoteCode::NoSamples,
            format!("{side} has no samples or a non-finite one"),
        ));
        return r;
    };

    if b.unit != c.unit {
        r.notes.push(note(
            NoteCode::UnitMismatch,
            format!(
                "baseline unit \"{}\" differs from current unit \"{}\"; r8n does not convert units",
                b.unit, c.unit
            ),
        ));
        return r;
    }

    // The change is reported even when the direction is unknown, so the user
    // can see what moved while r8n refuses to call it good or bad.
    let absolute = cs.median - bs.median;
    if !absolute.is_finite() {
        r.notes.push(note(
            NoteCode::NumericOverflow,
            "the difference of the medians is too large to represent",
        ));
        return r;
    }
    let relative = (bs.median != 0.0).then(|| absolute / bs.median.abs());
    r.change = Some(Change { absolute, relative });

    let direction = match (rule.direction, b.direction, c.direction) {
        (Some(wanted), from_b, from_c) => {
            for (side, given) in [("baseline", from_b), ("current", from_c)] {
                if let Some(given) = given.filter(|g| *g != wanted) {
                    r.notes.push(note(
                        NoteCode::DirectionOverridden,
                        format!("the {side} file says {given}, but the policy says {wanted}"),
                    ));
                }
            }
            wanted
        }
        (None, Some(x), Some(y)) if x != y => {
            r.notes.push(note(
                NoteCode::DirectionMismatch,
                format!("baseline says {x} but current says {y}"),
            ));
            return r;
        }
        (None, Some(d), _) | (None, None, Some(d)) => d,
        (None, None, None) => {
            r.notes.push(note(
                NoteCode::MissingDirection,
                "neither run says whether lower or higher is better; r8n does not guess",
            ));
            return r;
        }
    };
    r.direction = Some(direction);

    quality_notes(&mut r.notes, &rule.threshold, &bs, &cs, relative);

    r.test = run_test(&b.samples, &c.samples, rule);
    r.evidence.statistical = match r.test {
        None => Statistical::NotTested,
        Some(t) if t.p_value < t.alpha => Statistical::Significant,
        Some(_) => Statistical::NotSignificant,
    };

    if absolute == 0.0 {
        r.status = Status::Unchanged;
        return r;
    }
    let larger_median = bs.median.abs().max(cs.median.abs());
    let exceeds = match rule.threshold {
        Threshold::Relative {
            value,
            min_abs_change,
        } => {
            if relative.is_none() {
                r.notes.push(note(
                    NoteCode::ZeroBaseline,
                    "baseline median is 0, so a relative change is undefined; use an absolute threshold for this metric",
                ));
                return r;
            }
            reaches(absolute, value * bs.median.abs(), larger_median)
                && reaches(absolute, min_abs_change.unwrap_or(0.0), larger_median)
        }
        Threshold::Absolute { value } => reaches(absolute, value, larger_median),
    };
    if !exceeds {
        r.status = Status::Unchanged;
        return r;
    }

    match r.test {
        Some(_) if r.evidence.statistical == Statistical::NotSignificant => {
            r.status = Status::Inconclusive;
            return r;
        }
        // The test compares whole distributions, so when their shapes differ
        // it can be significant in the direction opposite to the medians.
        Some(t) if (t.u - (bs.n as f64 * cs.n as f64) / 2.0) * absolute < 0.0 => {
            r.status = Status::Inconclusive;
            r.notes.push(note(
                NoteCode::MedianTestDisagree,
                "the median moved one way but the samples as a whole moved the other; the distribution changed shape, look at the raw samples",
            ));
            return r;
        }
        Some(_) => {}
        None => {
            let why = if bs.n.min(cs.n) < rule.min_samples {
                format!("a statistical test needs {} on each side", rule.min_samples)
            } else {
                format!("too few for p < {} to be possible", rule.alpha)
            };
            r.notes.push(note(
                NoteCode::InsufficientSamples,
                format!(
                    "{} baseline and {} current samples; {why}, so this is judged by threshold only",
                    bs.n, cs.n
                ),
            ));
        }
    }
    r.status = if is_worse(direction, absolute) {
        Status::Regression
    } else {
        Status::Improvement
    };
    if environment == ComparabilityStatus::Differs {
        r.notes.push(note(
            NoteCode::EnvironmentDiffers,
            "the runs differ in environment (see comparability); the change may come from the machine, not the code",
        ));
    }
    r.confidence = confidence(r.evidence);
    r
}

/// Warnings about measurement quality. They never change the status.
fn quality_notes(
    notes: &mut Vec<Note>,
    threshold: &Threshold,
    bs: &Summary,
    cs: &Summary,
    relative: Option<f64>,
) {
    match *threshold {
        Threshold::Relative { value, .. } => {
            if relative.is_some() && bs.median * cs.median < 0.0 {
                notes.push(note(
                    NoteCode::UnstableRelativeChange,
                    format!(
                        "the median changed sign ({} → {}); a relative change means little here, consider an absolute threshold",
                        bs.median, cs.median
                    ),
                ));
            } else if bs.min < 0.0 && bs.max > 0.0 {
                notes.push(note(
                    NoteCode::UnstableRelativeChange,
                    "baseline samples span zero; a relative change means little here, consider an absolute threshold",
                ));
            }
            if value > 0.0 {
                for (side, s) in [("baseline", bs), ("current", cs)] {
                    if let Some(cv) = s.cv.filter(|cv| *cv > value / 2.0) {
                        notes.push(note(
                            NoteCode::HighVariance,
                            format!(
                                "{side} cv {} is more than half the {} threshold; noise alone may cross it",
                                pct(cv),
                                pct(value)
                            ),
                        ));
                    }
                }
            }
        }
        Threshold::Absolute { value } => {
            if value > 0.0 {
                for (side, s) in [("baseline", bs), ("current", cs)] {
                    if let Some(sd) = s.stddev.filter(|sd| *sd > value / 2.0) {
                        notes.push(note(
                            NoteCode::HighVariance,
                            format!(
                                "{side} stddev {sd} is more than half the absolute threshold {value}; noise alone may cross it"
                            ),
                        ));
                    }
                }
            }
        }
    }
}
