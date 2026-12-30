//! Two-sided Mann-Whitney U test, checked against SciPy in `tests/mwu.rs`.
//!
//! Its null hypothesis is that both sample sets come from the same
//! distribution, and it assumes the samples are independent. It is not a test
//! of the medians, and p is not the probability of a regression.

use serde::Serialize;

/// Largest sample size (per side) for which the exact distribution is used.
const EXACT_MAX_N: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Exact null distribution: no ties and at most 20 samples on each side.
    Exact,
    /// Normal approximation with tie and continuity corrections.
    NormalApproximation,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MwuResult {
    /// The U statistic of `y`: the number of (x, y) pairs with y > x, counting
    /// a tied pair as one half. `u / (n_x · n_y)` estimates P(y > x).
    pub u: f64,
    pub p_value: f64,
    pub method: Method,
}

/// Compare two sample sets. `None` if either is empty or holds a non-finite
/// value.
pub fn mann_whitney_u(x: &[f64], y: &[f64]) -> Option<MwuResult> {
    if x.is_empty() || y.is_empty() || x.iter().chain(y).any(|v| !v.is_finite()) {
        return None;
    }
    let (nx, ny) = (x.len(), y.len());
    let n = nx + ny;
    let mut all: Vec<(f64, bool)> = x
        .iter()
        .map(|&v| (v, false))
        .chain(y.iter().map(|&v| (v, true)))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));

    // Walk groups of equal values. Twice the U statistic of y stays an
    // integer: 2 per smaller x and 1 per tied x, for every y.
    let mut twice_u: u64 = 0;
    let mut tie_sum = 0.0; // Σ (t³ − t) over tie groups of size t
    let mut x_below: u64 = 0;
    for group in all.chunk_by(|a, b| a.0 == b.0) {
        let y_here = group.iter().filter(|(_, is_y)| *is_y).count() as u64;
        let x_here = group.len() as u64 - y_here;
        twice_u += y_here * (2 * x_below + x_here);
        x_below += x_here;
        let t = group.len() as f64;
        tie_sum += t * t * t - t;
    }

    let pairs = nx as u64 * ny as u64;
    let twice_larger_u = twice_u.max(2 * pairs - twice_u);
    let (p_value, method) = if tie_sum == 0.0 && nx.max(ny) <= EXACT_MAX_N {
        // Without ties U is an integer. By symmetry the upper tail from the
        // larger U equals the lower tail up to the smaller one.
        let smaller_u = (pairs - twice_larger_u / 2) as usize;
        (exact_p(nx, ny, smaller_u), Method::Exact)
    } else {
        let (a, b, n) = (nx as f64, ny as f64, n as f64);
        let variance = a * b / 12.0 * ((n + 1.0) - tie_sum / (n * (n - 1.0)));
        let distance = twice_larger_u as f64 / 2.0 - a * b / 2.0 - 0.5;
        // All values equal: no variance, and no evidence of a difference.
        let p = if variance > 0.0 {
            erfc(distance / variance.sqrt() / std::f64::consts::SQRT_2).min(1.0)
        } else {
            1.0
        };
        (p, Method::NormalApproximation)
    };
    Some(MwuResult {
        u: twice_u as f64 / 2.0,
        p_value,
        method,
    })
}

/// The smallest two-sided p these sample sizes can produce however far apart
/// the sets are: 2 / C(n_x + n_y, n_x). If it is not below alpha, no data can
/// be significant and running the test is pointless.
pub fn min_attainable_p(nx: usize, ny: usize) -> f64 {
    (2.0 / binomial(nx, ny)).min(1.0)
}

/// C(a + b, a) as f64; infinite when too large to represent.
fn binomial(a: usize, b: usize) -> f64 {
    let (small, large) = (a.min(b), a.max(b));
    (1..=small).fold(1.0, |c, i| c * (large + i) as f64 / i as f64)
}

/// 2 · P(U ≤ u) under the null hypothesis, without ties.
fn exact_p(nx: usize, ny: usize, u: usize) -> f64 {
    let counts = u_counts(nx, ny);
    let tail: i64 = counts[..=u].iter().sum();
    let total: i64 = counts.iter().sum();
    (2.0 * tail as f64 / total as f64).min(1.0)
}

/// How many of the C(nx + ny, nx) orderings give each U = 0 ..= nx·ny: the
/// coefficients of the Gaussian binomial Π (1 − q^(ny+j)) / (1 − q^j), built
/// one factor pair at a time. At 20 + 20 the total is about 1.4e11, far
/// inside i64.
fn u_counts(nx: usize, ny: usize) -> Vec<i64> {
    let mut c = vec![0i64; nx * ny + 1];
    c[0] = 1;
    for j in 1..=nx {
        for i in (ny + j..c.len()).rev() {
            c[i] -= c[i - ny - j];
        }
        for i in j..c.len() {
            c[i] += c[i - j];
        }
    }
    c
}

/// Complementary error function. The two-sided normal tail is
/// 2 · P(Z > z) = erfc(z / √2).
fn erfc(x: f64) -> f64 {
    if x < 0.0 {
        return 2.0 - erfc(-x);
    }
    let gauss = (-x * x).exp() / std::f64::consts::PI.sqrt();
    if x < 2.0 {
        // erf(x) = 2/√π · e^(−x²) · Σ 2ᵏ x^(2k+1) / (2k+1)!!
        // Every term is positive, so nothing cancels inside the sum.
        let mut term = x;
        let mut sum = x;
        let mut k = 1.0;
        while term > sum * 1e-17 {
            term *= 2.0 * x * x / (2.0 * k + 1.0);
            sum += term;
            k += 1.0;
        }
        1.0 - 2.0 * gauss * sum
    } else {
        // Continued fraction, accurate in the far tail where 1 − erf is not:
        // erfc(x) = e^(−x²)/√π · 1/(x + (1/2)/(x + (2/2)/(x + (3/2)/(x + …
        let tail = (1..=100).rev().fold(x, |f, k| x + f64::from(k) / 2.0 / f);
        gauss / tail
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u_counts_match_small_cases_by_hand() {
        assert_eq!(u_counts(2, 2), vec![1, 1, 2, 1, 1]);
        assert_eq!(u_counts(1, 3), vec![1, 1, 1, 1]);
    }

    #[test]
    fn u_counts_are_symmetric_and_complete() {
        for nx in 1..=EXACT_MAX_N {
            for ny in 1..=EXACT_MAX_N {
                let c = u_counts(nx, ny);
                assert!(c.iter().eq(c.iter().rev()), "{nx},{ny}");
                assert!(c.iter().all(|&v| v > 0), "{nx},{ny}");
                let total = c.iter().sum::<i64>() as f64;
                assert!((total / binomial(nx, ny) - 1.0).abs() < 1e-12, "{nx},{ny}");
            }
        }
    }

    #[test]
    fn erfc_branches_meet() {
        // The value itself is checked through the SciPy p-values.
        let (below, above) = (erfc(2.0 - 1e-12), erfc(2.0));
        assert!((below / above - 1.0).abs() < 1e-10, "{below} {above}");
        assert_eq!(erfc(0.0), 1.0);
        assert!((erfc(-1.0) + erfc(1.0) - 2.0).abs() < 1e-15);
    }
}
