//! Descriptive statistics of one sample set, and the two-sample test.
//!
//! Of the summary only `median` drives decisions. The rest is reported for
//! context and for the noise note (`cv`, `stddev`).

mod mann_whitney;

use serde::Serialize;

pub use mann_whitney::{Method, MwuResult, mann_whitney_u, min_attainable_p};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    pub n: usize,
    pub median: f64,
    pub mean: f64,
    /// Sample standard deviation (n − 1). `None` when n = 1.
    pub stddev: Option<f64>,
    /// Coefficient of variation, stddev / |mean|. `None` when stddev is
    /// undefined or the mean is 0.
    pub cv: Option<f64>,
    pub min: f64,
    pub max: f64,
}

impl Summary {
    /// `None` for an empty slice or one containing a non-finite value, which a
    /// `Run` from `parse_run` never has. The input order is not changed.
    pub fn of(samples: &[f64]) -> Option<Summary> {
        if samples.is_empty() || samples.iter().any(|x| !x.is_finite()) {
            return None;
        }
        let n = samples.len();
        let mut sorted = samples.to_vec();
        sorted.sort_by(f64::total_cmp);

        let median = if n % 2 == 1 {
            sorted[n / 2]
        } else {
            // Halve before adding so two values near f64::MAX do not overflow.
            sorted[n / 2 - 1] / 2.0 + sorted[n / 2] / 2.0
        };
        let mean = samples.iter().map(|x| x / n as f64).sum::<f64>();
        let stddev = (n > 1).then(|| {
            let ss: f64 = samples.iter().map(|x| (x - mean).powi(2)).sum();
            (ss / (n - 1) as f64).sqrt()
        });
        let cv = match stddev {
            Some(s) if mean != 0.0 => Some(s / mean.abs()),
            _ => None,
        };
        Some(Summary {
            n,
            median,
            mean,
            stddev: stddev.filter(|s| s.is_finite()),
            cv: cv.filter(|c| c.is_finite()),
            min: sorted[0],
            max: sorted[n - 1],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_and_even_median_ignore_order() {
        assert_eq!(Summary::of(&[3.0, 1.0, 2.0]).unwrap().median, 2.0);
        assert_eq!(Summary::of(&[4.0, 1.0, 3.0, 2.0]).unwrap().median, 2.5);
        assert_eq!(Summary::of(&[-0.17, -0.02]).unwrap().median, -0.095);
    }

    #[test]
    fn spread() {
        let s = Summary::of(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]).unwrap();
        assert_eq!((s.n, s.min, s.max, s.mean), (8, 2.0, 9.0, 5.0));
        let sd = s.stddev.unwrap();
        assert!((sd - 2.138_089_935).abs() < 1e-9, "{sd}");
        assert!((s.cv.unwrap() - sd / 5.0).abs() < 1e-15);
    }

    #[test]
    fn single_sample_has_no_spread() {
        let s = Summary::of(&[81.2]).unwrap();
        assert_eq!((s.median, s.mean, s.stddev, s.cv), (81.2, 81.2, None, None));
    }

    #[test]
    fn zero_mean_has_no_cv() {
        let s = Summary::of(&[-1.0, 1.0]).unwrap();
        assert_eq!(s.mean, 0.0);
        assert!(s.stddev.is_some());
        assert_eq!(s.cv, None);
    }

    #[test]
    fn rejects_empty_and_non_finite() {
        assert_eq!(Summary::of(&[]), None);
        assert_eq!(Summary::of(&[1.0, f64::NAN]), None);
    }

    #[test]
    fn does_not_overflow_near_max() {
        let s = Summary::of(&[f64::MAX, f64::MAX]).unwrap();
        assert_eq!(s.median, f64::MAX);
        assert_eq!(s.mean, f64::MAX);
    }
}
