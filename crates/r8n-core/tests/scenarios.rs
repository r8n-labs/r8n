//! Error rates of the whole decision on synthetic data, as a regression test:
//! fixed seeds, few conditions, wide margins. The full grid behind the
//! defaults is `cargo run --release -p r8n-core --example mwu_study`.

#[path = "support/sim.rs"]
mod sim;

use r8n_core::Policy;
use sim::{Cell, Noise, Rates, rates};

const TRIALS: usize = 2000;

fn measure(noise: Noise, n: usize, cv: f64, change: f64) -> Rates {
    let cell = Cell {
        noise,
        n,
        cv,
        change,
    };
    let r = rates(&cell, &Policy::default(), TRIALS);
    println!("{cell:?} -> {r:?}");
    r
}

const INDEPENDENT: [Noise; 4] = [
    Noise::Normal,
    Noise::Skewed,
    Noise::Spikes,
    Noise::Rounded(1.0),
];

#[test]
fn no_false_regression_when_noise_is_low() {
    for noise in INDEPENDENT {
        let r = measure(noise, 10, 0.01, 0.0);
        assert_eq!(r.regression, 0.0, "{noise:?}");
    }
}

#[test]
fn test_keeps_its_false_positive_rate_on_independent_samples() {
    for noise in INDEPENDENT {
        for n in [5, 10, 25] {
            // alpha = 0.05 plus about three standard errors.
            let r = measure(noise, n, 0.05, 0.0);
            assert!(r.significant < 0.066, "{noise:?} n = {n}: {r:?}");
        }
    }
}

#[test]
fn heavy_noise_rarely_causes_a_false_regression() {
    // At cv 10% the threshold alone is crossed all the time; the test holds
    // the slower half of its false positives to about alpha / 2.
    for n in [5, 10] {
        let r = measure(Noise::Normal, n, 0.10, 0.0);
        assert!(r.regression < 0.04, "n = {n}: {r:?}");
        assert!(r.inconclusive > 0.1, "n = {n}: {r:?}");
    }
}

#[test]
fn clear_regressions_are_caught() {
    for noise in INDEPENDENT {
        // Outliers land in either run and hide some regressions: about 93%.
        let expected = if noise == Noise::Spikes { 0.9 } else { 0.98 };
        let r = measure(noise, 10, 0.01, 0.075);
        assert!(r.regression > expected, "{noise:?}: {r:?}");
    }
    let r = measure(Noise::Normal, 10, 0.05, 0.15);
    assert!(r.regression > 0.95, "{r:?}");
}

#[test]
fn a_change_equal_to_the_threshold_is_a_coin_flip() {
    // The measured median lands on either side of the true one, so a true +5%
    // meets a 5% threshold about half the time, whatever the test says.
    let r = measure(Noise::Normal, 10, 0.01, 0.05);
    assert!((0.4..0.6).contains(&r.regression), "{r:?}");
    assert!(r.significant > 0.99, "{r:?}");
}

#[test]
fn dependent_samples_break_the_false_positive_rate() {
    // Not a goal but a documented limitation (docs/03-analysis.md §10.4): if
    // this ever fails, the documentation is out of date.
    let r = measure(Noise::Autocorrelated(0.8), 20, 0.05, 0.0);
    assert!(r.significant > 0.2, "{r:?}");
    let r = measure(Noise::RunShift(0.02), 20, 0.01, 0.0);
    assert!(r.significant > 0.5, "{r:?}");
}
