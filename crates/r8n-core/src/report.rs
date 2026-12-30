//! The comparison report: the JSON contract that other programs read
//! (`report_version` 1, schema in `schema/report.v1.json`).
//!
//! Three layers are kept apart on purpose:
//! - measurement: `baseline`/`current` summaries and `change` (what was seen),
//! - verdict: `status`, `confidence`, `evidence`, `notes` (what it means),
//! - policy: `gate` (what to do about it).
//!
//! Versioning: adding a field or a new enum value for `notes[].code` is not a
//! breaking change, so consumers must ignore what they do not know. Removing
//! or renaming a field, or changing a field's meaning, bumps `report_version`.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::model::{Direction, MetricKey};
use crate::policy::{FailOn, LowConfidence, Threshold};
use crate::stats::{Method, Summary};

pub const REPORT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub report_version: u32,
    pub r8n_version: String,
    pub baseline: RunInfo,
    pub current: RunInfo,
    pub comparability: Comparability,
    /// Sorted by (benchmark, metric), so the order does not depend on the
    /// order of measurements in either file.
    pub results: Vec<MetricComparison>,
    pub summary: Counts,
    pub gate: Gate,
}

/// Run metadata, echoed so a report can be read on its own.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunInfo {
    pub revision: Option<String>,
    pub branch: Option<String>,
    pub timestamp: Option<String>,
    pub environment: BTreeMap<String, String>,
}

/// Whether the two runs can be compared fairly, judged by the environment
/// keys in `must_match` (docs/03-analysis.md §8).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparability {
    pub status: ComparabilityStatus,
    pub must_match: Vec<String>,
    /// `must_match` keys present on both sides with different values.
    pub differences: Vec<EnvDifference>,
    /// `must_match` keys missing on at least one side, so not checked.
    pub unchecked: Vec<String>,
    /// Other keys present on both sides with different values. Shown for
    /// context; they do not affect `status`.
    pub other_differences: Vec<EnvDifference>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ComparabilityStatus {
    /// Every `must_match` key is present on both sides and equal.
    Same,
    /// At least one `must_match` key differs.
    Differs,
    /// Nothing differs, but some `must_match` key could not be checked.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EnvDifference {
    pub key: String,
    pub baseline: String,
    pub current: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MetricComparison {
    #[serde(flatten)]
    pub key: MetricKey,
    /// The baseline's unit (the current one for `new`). On a mismatch both
    /// are named in the `unit_mismatch` note.
    pub unit: String,
    /// The direction used for the verdict; `None` when it could not be found.
    pub direction: Option<Direction>,
    pub status: Status,
    pub confidence: Confidence,
    pub evidence: Evidence,
    pub baseline: Option<Summary>,
    pub current: Option<Summary>,
    /// `None` when the two sides cannot be subtracted (missing, new, unit
    /// mismatch, no samples).
    pub change: Option<Change>,
    pub threshold: Threshold,
    /// The statistical test. `None` when it did not run: `evidence.statistical`
    /// is then `not_tested`.
    pub test: Option<Test>,
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Regression,
    Improvement,
    Unchanged,
    Inconclusive,
    Missing,
    New,
    Invalid,
    Ignored,
}

/// How far the verdict can be trusted. `high` needs a significant statistical
/// test *and* comparable environments; see `evidence` for which part is weak.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    High,
    Low,
    None,
}

/// The two independent sources of doubt behind `confidence`, reported
/// separately so a reader can tell "too few samples" from "different machine".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Evidence {
    pub statistical: Statistical,
    pub environment: ComparabilityStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Statistical {
    /// A test ran and p < alpha.
    Significant,
    /// A test ran and p ≥ alpha.
    NotSignificant,
    /// No test ran: too few samples, or the two sides cannot be compared.
    NotTested,
}

/// The two-sided test behind `evidence.statistical`. It runs whenever there
/// are enough samples, so an `unchanged` result can carry a small p: a real
/// but unimportant change.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Test {
    pub name: TestName,
    pub method: Method,
    /// Pairs (baseline, current) in which current is larger, ties counting
    /// one half.
    pub u: f64,
    pub p_value: f64,
    /// The significance level p was judged against.
    pub alpha: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TestName {
    MannWhitneyU,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Change {
    /// current median − baseline median. The sign says whether the value went
    /// up or down, not whether that is good.
    pub absolute: f64,
    /// absolute / |baseline median|. `None` when the baseline median is 0.
    pub relative: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Note {
    pub code: NoteCode,
    pub message: String,
}

/// Machine-readable reason codes. Consumers should branch on these, not on
/// `message`, and ignore codes they do not know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteCode {
    // Why the verdict could not be made (status = invalid).
    NoSamples,
    UnitMismatch,
    MissingDirection,
    DirectionMismatch,
    ZeroBaseline,
    NumericOverflow,
    // Why confidence is low.
    InsufficientSamples,
    EnvironmentDiffers,
    // Why a significant change is still inconclusive.
    MedianTestDisagree,
    // The policy says otherwise than the result files.
    DirectionOverridden,
    // Measurement quality warnings.
    HighVariance,
    UnstableRelativeChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Counts {
    pub total: usize,
    pub regression: usize,
    pub improvement: usize,
    pub unchanged: usize,
    pub inconclusive: usize,
    pub missing: usize,
    pub new: usize,
    pub invalid: usize,
    pub ignored: usize,
}

impl Counts {
    pub fn of(results: &[MetricComparison]) -> Counts {
        let mut c = Counts {
            total: results.len(),
            ..Counts::default()
        };
        for r in results {
            let slot = match r.status {
                Status::Regression => &mut c.regression,
                Status::Improvement => &mut c.improvement,
                Status::Unchanged => &mut c.unchanged,
                Status::Inconclusive => &mut c.inconclusive,
                Status::Missing => &mut c.missing,
                Status::New => &mut c.new,
                Status::Invalid => &mut c.invalid,
                Status::Ignored => &mut c.ignored,
            };
            *slot += 1;
        }
        c
    }
}

/// The gate decision and the policy that produced it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Gate {
    // The policy for every metric not listed in `overrides`.
    pub fail_on: FailOn,
    pub low_confidence: LowConfidence,
    pub passed: bool,
    /// Results that fail the gate.
    pub failing: Vec<MetricKey>,
    /// Results that would fail it, but only warn because their confidence is
    /// low and `low_confidence` is `warn`.
    pub warned: Vec<MetricKey>,
    /// Metrics judged by a different gate policy than the one above.
    pub overrides: Vec<GateOverride>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GateOverride {
    #[serde(flatten)]
    pub key: MetricKey,
    pub fail_on: FailOn,
    pub low_confidence: LowConfidence,
}
