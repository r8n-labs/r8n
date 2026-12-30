//! Domain model: a validated, normalized benchmark run.
//!
//! These types are what the rest of r8n works with. A `Run` returned by
//! [`crate::parse_run`] upholds the v1 invariants: at least one measurement,
//! every measurement has at least one finite sample, and keys are unique.
//!
//! The fields are public so that adapters and tests can build values directly,
//! which means those invariants are a convention, not a type guarantee.
//! Code that consumes a `Run` (such as [`crate::compare`]) must therefore not
//! panic on a value that breaks them; it reports such entries as invalid.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Which way a metric gets better.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    LowerIsBetter,
    HigherIsBetter,
}

impl Direction {
    /// The spelling used in result files and reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::LowerIsBetter => "lower_is_better",
            Direction::HigherIsBetter => "higher_is_better",
        }
    }

    pub(crate) fn from_str(s: &str) -> Option<Self> {
        match s {
            "lower_is_better" => Some(Direction::LowerIsBetter),
            "higher_is_better" => Some(Direction::HigherIsBetter),
            _ => None,
        }
    }
}

impl fmt::Display for Direction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The key that pairs a baseline measurement with a current one.
/// Compared as exact, case-sensitive strings.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct MetricKey {
    pub benchmark: String,
    pub metric: String,
}

impl fmt::Display for MetricKey {
    /// `benchmark › metric`. `/` and `.` are not used as separators because
    /// benchmark names already contain them.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} › {}", self.benchmark, self.metric)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Measurement {
    #[serde(flatten)]
    pub key: MetricKey,
    pub unit: String,
    /// `None` means the result file did not say; the policy may supply it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
    /// Never empty; every value is finite. A `value` shorthand becomes one sample.
    pub samples: Vec<f64>,
}

/// One result file: one benchmark run in one environment. Serializes to a
/// schema v1 result file.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Run {
    pub schema_version: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Kept as written (RFC 3339 expected); core does not interpret it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    pub environment: BTreeMap<String, String>,
    /// In order of first appearance in the file; keys are unique.
    pub measurements: Vec<Measurement>,
}
