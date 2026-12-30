//! r8n-core: the result file model, its validation, and the comparison
//! engine. This crate does no I/O: inputs and outputs are Rust values and
//! strings.

mod compare;
pub mod model;
pub mod policy;
pub mod report;
pub mod stats;
mod validate;

pub use compare::{comparability, compare, evaluate_gate};
pub use model::{Direction, Measurement, MetricKey, Run};
pub use policy::{FailOn, GatePolicy, LowConfidence, MetricRule, Policy, Rule, Threshold};
pub use report::Report;
pub use validate::{Issue, ParseError, Parsed, SUPPORTED_SCHEMA_VERSION, parse_run};

/// JSON Schema (draft 2020-12) of the result file, schema version 1.
///
/// The schema documents the shape for editors and external tools. It cannot
/// express every rule (for example, duplicate keys with conflicting units), so
/// [`parse_run`] remains the authority.
pub const RUN_SCHEMA_V1: &str = include_str!("../schema/run.v1.json");

/// JSON Schema (draft 2020-12) of the comparison report, `report_version` 1.
pub const REPORT_SCHEMA_V1: &str = include_str!("../schema/report.v1.json");

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;
