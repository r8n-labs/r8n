//! Synthetic benchmark runs with a known truth, judged by the real
//! `compare()`. Shared by `tests/scenarios.rs` and `examples/mwu_study.rs`.
//!
//! The generator is written out here rather than taken from a crate so that
//! the same seed gives the same samples in every future version.

use std::collections::BTreeMap;

use r8n_core::report::{MetricComparison, Statistical, Status};
use r8n_core::{Direction, Measurement, MetricKey, Policy, Run, compare};

/// SplitMix64.
pub struct Rng(u64);

impl Rng {
    /// A stream that depends only on the label, so results do not depend on
    /// the order (or thread) in which experiments run.
    pub fn from_label(label: &str) -> Rng {
        // FNV-1a
        Rng(label.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        }))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in (0, 1].
    fn uniform(&mut self) -> f64 {
        ((self.next() >> 11) + 1) as f64 / (1u64 << 53) as f64
    }

    fn normal(&mut self) -> f64 {
        let radius = (-2.0 * self.uniform().ln()).sqrt();
        radius * (2.0 * std::f64::consts::PI * self.uniform()).cos()
    }
}

/// How samples scatter around the true median. `cv` in [`Cell`] sets the
/// scale; every model leaves the median where it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Noise {
    Normal,
    /// Exponential tail to the right, a hard floor on the left: typical timings.
    Skewed,
    /// Normal, but one sample in ten is 30% slower (preemption, GC).
    Spikes,
    /// Normal, rounded to a grid of this many standard deviations: ties.
    Rounded(f64),
    /// Each sample correlates with the previous one (AR(1) with this rho).
    Autocorrelated(f64),
    /// Each whole run is also shifted by a random amount with this relative
    /// standard deviation (another process, machine state or drift).
    RunShift(f64),
}

/// One experimental condition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    pub noise: Noise,
    pub n: usize,
    /// Noise standard deviation relative to the baseline median.
    pub cv: f64,
    /// True relative change of the current run; 0 makes it an A/A comparison.
    pub change: f64,
}

/// What happened over all trials of a cell, as fractions.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rates {
    /// p < alpha, whatever the size of the change.
    pub significant: f64,
    pub regression: f64,
    pub inconclusive: f64,
}

pub fn samples(cell: &Cell, change: f64, rng: &mut Rng) -> Vec<f64> {
    let Cell { noise, n, cv, .. } = *cell;
    let median = 100.0 * (1.0 + change);
    let sd = median * cv;
    let shift = match noise {
        Noise::RunShift(s) => median * s * rng.normal(),
        _ => 0.0,
    };
    let mut previous = rng.normal();
    (0..n)
        .map(|_| match noise {
            Noise::Normal | Noise::RunShift(_) => median + shift + sd * rng.normal(),
            Noise::Skewed => median + sd * (-rng.uniform().ln() - std::f64::consts::LN_2),
            Noise::Spikes => {
                let x = median + sd * rng.normal();
                if rng.uniform() <= 0.1 { x * 1.3 } else { x }
            }
            Noise::Rounded(grid) => {
                // One grid for both runs, like a timer's resolution.
                let step = 100.0 * cv * grid;
                ((median + sd * rng.normal()) / step).round() * step
            }
            Noise::Autocorrelated(rho) => {
                previous = rho * previous + (1.0 - rho * rho).sqrt() * rng.normal();
                median + sd * previous
            }
        })
        .collect()
}

fn run_of(samples: Vec<f64>) -> Run {
    Run {
        schema_version: 1,
        revision: None,
        branch: None,
        timestamp: None,
        environment: BTreeMap::new(),
        measurements: vec![Measurement {
            key: MetricKey {
                benchmark: "b".into(),
                metric: "duration".into(),
            },
            unit: "ms".into(),
            direction: Some(Direction::LowerIsBetter),
            samples,
        }],
    }
}

/// Draw a baseline and a current run and compare them, once.
pub fn trial(cell: &Cell, policy: &Policy, rng: &mut Rng) -> MetricComparison {
    let baseline = run_of(samples(cell, 0.0, rng));
    let current = run_of(samples(cell, cell.change, rng));
    compare(&baseline, &current, policy).results.remove(0)
}

pub fn rates(cell: &Cell, policy: &Policy, trials: usize) -> Rates {
    let mut rng = Rng::from_label(&format!("{cell:?}"));
    let (mut significant, mut regression, mut inconclusive) = (0, 0, 0);
    for _ in 0..trials {
        let result = trial(cell, policy, &mut rng);
        if result.evidence.statistical == Statistical::Significant {
            significant += 1;
        }
        match result.status {
            Status::Regression => regression += 1,
            Status::Inconclusive => inconclusive += 1,
            _ => {}
        }
    }
    let rate = |count: usize| count as f64 / trials as f64;
    Rates {
        significant: rate(significant),
        regression: rate(regression),
        inconclusive: rate(inconclusive),
    }
}
