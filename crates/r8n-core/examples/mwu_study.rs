//! How often is the verdict wrong? Simulates A/A comparisons and known
//! regressions through the real `compare()` and prints Markdown tables.
//!
//!     cargo run --release -p r8n-core --example mwu_study [TRIALS]
//!
//! Seeds are fixed: the same TRIALS prints the same tables.

#[path = "../tests/support/sim.rs"]
mod sim;

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use r8n_core::Policy;
use r8n_core::report::Status;
use sim::{Cell, Noise, Rates, Rng, rates, samples, trial};

const THREADS: usize = 4;
const CVS: [f64; 4] = [0.01, 0.02, 0.05, 0.10];

fn main() {
    let trials = match std::env::args().nth(1) {
        Some(s) => s.parse().expect("TRIALS must be a number"),
        None => 20_000,
    };
    let study = Study { trials };
    let policy = Policy::default();
    let mut threshold_only = policy.clone();
    threshold_only.defaults.min_samples = usize::MAX;
    let mut strict = policy.clone();
    strict.defaults.alpha = 0.01;

    println!(
        "{trials} trials per cell; standard error at most {:.2} points.",
        50.0 / (trials as f64).sqrt()
    );

    let aa = |noise, n, cv| Cell {
        noise,
        n,
        cv,
        change: 0.0,
    };

    println!("\n## 1. A/A: how often p < 0.05 (cv 5%)\n");
    let noises = [
        ("normal", Noise::Normal),
        ("skewed", Noise::Skewed),
        ("spikes", Noise::Spikes),
        ("ties, grid 0.5 sd", Noise::Rounded(0.5)),
        ("ties, grid 1 sd", Noise::Rounded(1.0)),
        ("ties, grid 3 sd", Noise::Rounded(3.0)),
    ];
    study.table(
        "n",
        &[5, 6, 7, 10, 15, 20, 30],
        &noises,
        |&n, &(_, noise)| aa(noise, n, 0.05),
        |n| n.to_string(),
        |(name, _)| name.to_string(),
        &policy,
        |r| r.significant,
    );

    println!("\n## 2. A/A: false regressions, threshold 5% and test\n");
    let cv_header = |cv: &f64| format!("cv {}%", cv * 100.0);
    let ns = [5, 7, 10, 15, 20, 30];
    let aa_normal = |&n: &usize, &cv: &f64| aa(Noise::Normal, n, cv);
    let show_n = |n: &usize| n.to_string();
    study.table("n", &ns, &CVS, aa_normal, show_n, cv_header, &policy, |r| {
        r.regression
    });

    println!("\n## 3. A/A: false regressions, threshold 5% only (what low confidence means)\n");
    study.table(
        "n",
        &[1, 2, 3, 4, 5, 7, 10, 20],
        &CVS,
        aa_normal,
        show_n,
        cv_header,
        &threshold_only,
        |r| r.regression,
    );

    let changes = [0.03, 0.05, 0.06, 0.075, 0.10, 0.15, 0.20];
    let change_header = |c: &f64| format!("+{}%", c * 100.0);
    for (i, cv) in CVS.into_iter().enumerate() {
        println!(
            "\n## 4.{} Detected as regression, cv {}%\n",
            i + 1,
            cv * 100.0
        );
        study.table(
            "n",
            &ns,
            &changes,
            |&n, &change| Cell {
                change,
                ..aa(Noise::Normal, n, cv)
            },
            show_n,
            change_header,
            &policy,
            |r| r.regression,
        );
    }

    println!("\n## 4.5 Left inconclusive (threshold crossed, p >= 0.05), cv 5%\n");
    study.table(
        "n",
        &ns,
        &[0.0, 0.05, 0.075, 0.10, 0.15],
        |&n, &change| Cell {
            change,
            ..aa(Noise::Normal, n, 0.05)
        },
        show_n,
        change_header,
        &policy,
        |r| r.inconclusive,
    );

    println!("\n## 5. Detected as regression without the test (threshold only), cv 5%\n");
    study.table(
        "n",
        &[1, 3, 4, 5, 10],
        &changes,
        |&n, &change| Cell {
            change,
            ..aa(Noise::Normal, n, 0.05)
        },
        show_n,
        change_header,
        &threshold_only,
        |r| r.regression,
    );

    println!("\n## 6. Alpha 0.01 instead of 0.05: regressions reported, cv 5%\n");
    study.table(
        "n",
        &ns,
        &[0.0, 0.075, 0.10, 0.15],
        |&n, &change| Cell {
            change,
            ..aa(Noise::Normal, n, 0.05)
        },
        show_n,
        change_header,
        &strict,
        |r| r.regression,
    );

    let dependent = [
        ("independent", Noise::Normal),
        ("rho 0.3", Noise::Autocorrelated(0.3)),
        ("rho 0.6", Noise::Autocorrelated(0.6)),
        ("rho 0.9", Noise::Autocorrelated(0.9)),
    ];
    let shifted = [
        ("run sd 0%", Noise::Normal),
        ("run sd 1%", Noise::RunShift(0.01)),
        ("run sd 2%", Noise::RunShift(0.02)),
        ("run sd 4%", Noise::RunShift(0.04)),
    ];
    let named = |(name, _): &(&str, Noise)| name.to_string();
    type Metric = (&'static str, &'static str, fn(&Rates) -> f64);
    let metrics: [Metric; 2] = [
        ("1", "p < 0.05", |r| r.significant),
        ("2", "false regressions", |r| r.regression),
    ];
    for (part, what, metric) in metrics {
        println!("\n## 7.{part} A/A, autocorrelated samples, cv 5%: {what}\n");
        study.table(
            "n",
            &[5, 10, 20, 30],
            &dependent,
            |&n, &(_, noise)| aa(noise, n, 0.05),
            show_n,
            named,
            &policy,
            metric,
        );
        println!("\n## 8.{part} A/A, each run shifted as a whole, cv within a run 1%: {what}\n");
        study.table(
            "n",
            &[5, 10, 20, 30],
            &shifted,
            |&n, &(_, noise)| aa(noise, n, 0.01),
            show_n,
            named,
            &policy,
            metric,
        );
    }

    println!("\n## 9. Ties: detected as regression, +10%, cv 5%\n");
    study.table(
        "n",
        &[5, 7, 10, 20],
        &noises,
        |&n, &(_, noise)| Cell {
            change: 0.10,
            ..aa(noise, n, 0.05)
        },
        show_n,
        named,
        &policy,
        |r| r.regression,
    );

    println!(
        "\n## 10. A lag-1 autocorrelation warning (r1 > 2/sqrt(n)): how often one side trips\n"
    );
    println!("| n | independent | rho 0.3 | rho 0.6 | rho 0.9 |\n|---|---|---|---|---|");
    for n in [5, 10, 20, 30, 50] {
        print!("| {n} |");
        for (_, noise) in dependent {
            print!(" {} |", pct(study.lag1_warnings(&aa(noise, n, 0.05))));
        }
        println!();
    }

    println!("\n## 11. Many metrics in one comparison, cv 5%\n");
    println!("Each suite has 100 or 20 metrics, some truly +10%, the rest unchanged.");
    println!("\"Any false\": suites with at least one false regression.");
    println!("\"Found\": share of the true regressions reported.\n");
    study.suites(&policy);
}

/// One way to turn the p-values of a whole suite into decisions.
#[derive(Clone, Copy)]
enum Correction {
    None,
    /// Holm: bounds the chance of any false positive in the suite.
    Holm,
    /// Benjamini-Hochberg: bounds the expected share of false positives.
    BenjaminiHochberg,
    /// No correction, but a second, independent measurement must agree.
    Rerun,
}

/// Which p-values stay significant at level `alpha`.
fn significant(p: &[f64], alpha: f64, correction: Correction) -> Vec<bool> {
    let m = p.len();
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by(|&a, &b| p[a].total_cmp(&p[b]));
    let kept = match correction {
        Correction::None | Correction::Rerun => order.iter().take_while(|&&i| p[i] < alpha).count(),
        Correction::Holm => (0..m)
            .take_while(|&k| p[order[k]] < alpha / (m - k) as f64)
            .count(),
        Correction::BenjaminiHochberg => (0..m)
            .rev()
            .find(|&k| p[order[k]] <= alpha * (k + 1) as f64 / m as f64)
            .map_or(0, |k| k + 1),
    };
    let mut keep = vec![false; m];
    for &i in &order[..kept] {
        keep[i] = true;
    }
    keep
}

struct Study {
    trials: usize,
}

impl Study {
    /// Run every row × column cell on a few threads, then print the table.
    #[allow(clippy::too_many_arguments)]
    fn table<R, C>(
        &self,
        corner: &str,
        rows: &[R],
        columns: &[C],
        cell: impl Fn(&R, &C) -> Cell,
        row_name: impl Fn(&R) -> String,
        column_name: impl Fn(&C) -> String,
        policy: &Policy,
        metric: impl Fn(&Rates) -> f64,
    ) {
        let cells: Vec<Cell> = rows
            .iter()
            .flat_map(|r| columns.iter().map(|c| cell(r, c)).collect::<Vec<_>>())
            .collect();
        let next = AtomicUsize::new(0);
        let done = Mutex::new(vec![Rates::default(); cells.len()]);
        thread::scope(|s| {
            for _ in 0..THREADS {
                s.spawn(|| {
                    while let Some((i, c)) = {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        cells.get(i).map(|c| (i, c))
                    } {
                        let r = rates(c, policy, self.trials);
                        done.lock().unwrap()[i] = r;
                    }
                });
            }
        });
        let done = done.into_inner().unwrap();

        let names: Vec<String> = columns.iter().map(column_name).collect();
        println!("| {corner} | {} |", names.join(" | "));
        println!("|{}", "---|".repeat(columns.len() + 1));
        for (row, results) in rows.iter().zip(done.chunks(columns.len())) {
            let values: Vec<String> = results.iter().map(|r| pct(metric(r))).collect();
            println!("| {} | {} |", row_name(row), values.join(" | "));
        }
    }

    fn suites(&self, policy: &Policy) {
        let corrections = [
            ("none", Correction::None),
            ("Holm", Correction::Holm),
            ("BH", Correction::BenjaminiHochberg),
            ("rerun", Correction::Rerun),
        ];
        let trials = self.trials / 10;
        let mut rows = Vec::new();
        for (m, regressed) in [(20, 1), (100, 1), (100, 10)] {
            for n in [5, 10, 20] {
                rows.push((m, regressed, n));
            }
        }
        let names: Vec<&str> = corrections.iter().map(|c| c.0).collect();
        println!(
            "| metrics | regressed | n | any false: {} | found: {} |",
            names.join(" | "),
            names.join(" | ")
        );
        println!("|{}", "---|".repeat(3 + 2 * corrections.len()));

        let run_row = |&(m, regressed, n): &(usize, usize, usize)| {
            let mut rng = Rng::from_label(&format!("suite {m} {regressed} {n}"));
            let mut any_false = [0; 4];
            let mut found = [0; 4];
            for _ in 0..trials {
                let mut p = Vec::with_capacity(m);
                let mut worse = Vec::with_capacity(m);
                let mut again = Vec::with_capacity(m);
                for i in 0..m {
                    let cell = Cell {
                        noise: Noise::Normal,
                        n,
                        cv: 0.05,
                        change: if i < regressed { 0.10 } else { 0.0 },
                    };
                    let first = trial(&cell, policy, &mut rng);
                    let second = trial(&cell, policy, &mut rng);
                    p.push(first.test.expect("n is large enough").p_value);
                    worse.push(first.status == Status::Regression);
                    again.push(second.status == Status::Regression);
                }
                for (k, (_, correction)) in corrections.iter().enumerate() {
                    let keep = significant(&p, policy.defaults.alpha, *correction);
                    let reported = |i: usize| {
                        worse[i]
                            && keep[i]
                            && (again[i] || !matches!(correction, Correction::Rerun))
                    };
                    any_false[k] += usize::from((regressed..m).any(reported));
                    found[k] += (0..regressed).filter(|&i| reported(i)).count();
                }
            }
            let any_false = any_false.map(|c| pct(c as f64 / trials as f64));
            let found = found.map(|c| pct(c as f64 / (trials * regressed) as f64));
            format!(
                "| {m} | {regressed} | {n} | {} | {} |",
                any_false.join(" | "),
                found.join(" | ")
            )
        };
        for chunk in rows.chunks(THREADS) {
            let lines: Vec<String> = thread::scope(|s| {
                let running: Vec<_> = chunk.iter().map(|r| s.spawn(|| run_row(r))).collect();
                running.into_iter().map(|h| h.join().unwrap()).collect()
            });
            println!("{}", lines.join("\n"));
        }
    }

    fn lag1_warnings(&self, cell: &Cell) -> f64 {
        let mut rng = Rng::from_label(&format!("lag1 {cell:?}"));
        let limit = 2.0 / (cell.n as f64).sqrt();
        let hits = (0..self.trials)
            .filter(|_| {
                // Both sides are always drawn, so trials stay aligned.
                let sides = [samples(cell, 0.0, &mut rng), samples(cell, 0.0, &mut rng)];
                sides.iter().any(|s| lag1(s) > limit)
            })
            .count();
        hits as f64 / self.trials as f64
    }
}

fn lag1(x: &[f64]) -> f64 {
    let mean = x.iter().sum::<f64>() / x.len() as f64;
    let total: f64 = x.iter().map(|v| (v - mean).powi(2)).sum();
    let lagged: f64 = x.windows(2).map(|w| (w[0] - mean) * (w[1] - mean)).sum();
    lagged / total
}

fn pct(x: f64) -> String {
    format!("{:.1}%", x * 100.0)
}
