//! The Mann-Whitney U test against SciPy (`scripts/gen_mwu_fixtures.py`).

use r8n_core::stats::{Method, mann_whitney_u, min_attainable_p};
use serde_json::Value;

const FIXTURE: &str = include_str!("fixtures/mwu/scipy.json");

fn floats(v: &Value) -> Vec<f64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect()
}

#[test]
fn matches_scipy() {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    let mut worst = [0.0_f64; 2];
    let mut seen = [0; 2];
    for case in cases {
        let name = &case["name"];
        let (x, y) = (floats(&case["x"]), floats(&case["y"]));
        let r = mann_whitney_u(&x, &y).unwrap();
        assert_eq!(r.u, case["u"].as_f64().unwrap(), "{name}: U");
        let (slot, method, tolerance) = match r.method {
            Method::Exact => (0, "exact", 1e-13),
            Method::NormalApproximation => (1, "normal_approximation", 1e-11),
        };
        assert_eq!(case["method"], method, "{name}: method");

        // Relative error, so tiny p-values are held to the same standard.
        let expected = case["p"].as_f64().unwrap();
        let error = (r.p_value - expected).abs() / expected;
        assert!(
            error <= tolerance,
            "{name}: p = {}, SciPy {expected}",
            r.p_value
        );
        worst[slot] = worst[slot].max(error);
        seen[slot] += 1;

        // Swapping the sides mirrors U and keeps p.
        let swapped = mann_whitney_u(&y, &x).unwrap();
        assert_eq!(swapped.p_value, r.p_value, "{name}: swapped p");
        assert_eq!(swapped.u + r.u, (x.len() * y.len()) as f64, "{name}");
    }
    assert!(seen[0] > 100 && seen[1] > 40, "cases per method: {seen:?}");
    println!(
        "exact: {} cases, worst relative error {:.1e}",
        seen[0], worst[0]
    );
    println!(
        "normal: {} cases, worst relative error {:.1e}",
        seen[1], worst[1]
    );
}

#[test]
fn sample_order_does_not_matter() {
    let a = mann_whitney_u(&[3.0, 1.0, 2.0, 2.0], &[5.0, 2.0, 4.0]).unwrap();
    let b = mann_whitney_u(&[2.0, 2.0, 1.0, 3.0], &[2.0, 4.0, 5.0]).unwrap();
    assert_eq!(a, b);
}

#[test]
fn identical_values_are_no_evidence() {
    let r = mann_whitney_u(&[7.0; 5], &[7.0; 8]).unwrap();
    assert_eq!((r.p_value, r.u), (1.0, 20.0));
    // The two zeros are equal, so this is a tie, not an ordering.
    assert_eq!(mann_whitney_u(&[0.0; 5], &[-0.0; 5]).unwrap().p_value, 1.0);
}

#[test]
fn unusable_input() {
    assert_eq!(mann_whitney_u(&[], &[1.0]), None);
    assert_eq!(mann_whitney_u(&[1.0], &[f64::NAN]), None);
}

#[test]
fn smallest_attainable_p() {
    // The table in docs/03-analysis.md §6.
    for (n, p) in [(2, 1.0 / 3.0), (3, 0.1), (4, 2.0 / 70.0), (5, 2.0 / 252.0)] {
        assert!((min_attainable_p(n, n) - p).abs() < 1e-15);
        let low: Vec<f64> = (0..n).map(|i| i as f64).collect();
        let high: Vec<f64> = low.iter().map(|v| v + 100.0).collect();
        let reached = mann_whitney_u(&low, &high).unwrap().p_value;
        assert!((reached - p).abs() < 1e-15, "n = {n}");
    }
    assert_eq!(min_attainable_p(1, 1), 1.0);
    assert_eq!(min_attainable_p(5000, 5000), 0.0);
}
