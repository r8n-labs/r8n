//! The terminal report. It always contains color codes; the caller strips
//! them where they are not wanted.

use std::fmt::Write;

use r8n_core::Report;
use r8n_core::report::{ComparabilityStatus, MetricComparison, RunInfo, Status};

use super::{
    Context, change_cell, confidence_cell, counts, current_cell, gate_cell, gate_counts,
    gate_policy, multiple_tests_hint, p_cell, printable, rows, summary_cell, threshold_cell, word,
};

const RED: &str = "\x1b[31m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const DIM: &str = "\x1b[2m";
const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

pub fn render(report: &Report, context: &Context) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "baseline: {}",
        run(&context.baseline, &report.baseline)
    );
    let _ = writeln!(out, "current:  {}", run(&context.current, &report.current));
    if let Some(config) = &context.config {
        let _ = writeln!(out, "config:   {}", printable(config));
    }
    let _ = writeln!(out);

    comparability(&mut out, report);

    let mut listed = rows(report, false);
    if context.show_all {
        listed.extend(rows(report, true));
    }
    if !listed.is_empty() {
        table(&mut out, report, &listed);
        let _ = writeln!(out);
    }

    let _ = writeln!(out, "{}", counts(report));
    if let Some(hint) = multiple_tests_hint(report) {
        let _ = writeln!(out, "{YELLOW}note:{RESET} {hint}");
    }
    let g = &report.gate;
    let verdict = if g.passed {
        format!("{BOLD}{GREEN}PASS{RESET}")
    } else {
        format!("{BOLD}{RED}FAIL{RESET}")
    };
    let detail = match gate_counts(g) {
        s if s.is_empty() => s,
        s => format!("  {s}"),
    };
    let _ = writeln!(out, "{verdict}{detail}  ({})", gate_policy(g));
    out
}

fn run(name: &str, info: &RunInfo) -> String {
    let meta: Vec<String> = [&info.revision, &info.branch]
        .into_iter()
        .flatten()
        .map(|s| printable(s))
        .collect();
    if meta.is_empty() {
        printable(name)
    } else {
        format!("{} ({})", printable(name), meta.join(", "))
    }
}

fn comparability(out: &mut String, report: &Report) {
    let c = &report.comparability;
    let unchecked = printable(&c.unchecked.join(", "));
    match c.status {
        ComparabilityStatus::Same => {}
        ComparabilityStatus::Differs => {
            let bang = format!("{BOLD}{YELLOW}!!{RESET}");
            let _ = writeln!(
                out,
                "{bang} RUNS ARE NOT COMPARABLE: the environment differs"
            );
            for d in &c.differences {
                let _ = writeln!(
                    out,
                    "{bang}   {}: \"{}\" -> \"{}\"",
                    printable(&d.key),
                    printable(&d.baseline),
                    printable(&d.current)
                );
            }
            if !c.unchecked.is_empty() {
                let _ = writeln!(out, "{bang}   not recorded on both sides: {unchecked}");
            }
            let _ = writeln!(
                out,
                "{bang} Changes may come from the machine, not the code. Confidence is capped at low."
            );
            let _ = writeln!(out);
        }
        ComparabilityStatus::Unknown => {
            let _ = writeln!(
                out,
                "{YELLOW}note:{RESET} environment not recorded on both sides for: {unchecked} (comparability cannot be checked)"
            );
            let _ = writeln!(out);
        }
    }
}

const HEADER: [&str; 9] = [
    "STATUS",
    "BENCHMARK › METRIC",
    "BASELINE",
    "CURRENT",
    "CHANGE",
    "THRESHOLD",
    "CONF",
    "P",
    "GATE",
];

fn table(out: &mut String, report: &Report, rows: &[&MetricComparison]) {
    let cells: Vec<[String; 9]> = rows
        .iter()
        .map(|r| {
            [
                word(&r.status),
                printable(&r.key.to_string()),
                summary_cell(r.baseline.as_ref(), &r.unit),
                current_cell(r),
                change_cell(r.change, &r.unit),
                threshold_cell(r),
                confidence_cell(r.confidence),
                p_cell(r),
                gate_cell(&report.gate, &r.key).to_string(),
            ]
        })
        .collect();
    let mut widths = HEADER.map(|h| h.chars().count());
    for row in &cells {
        for (w, cell) in widths.iter_mut().zip(row) {
            *w = (*w).max(cell.chars().count());
        }
    }
    // Pad first, then color: escape codes have no width.
    let line = |cols: [&str; 9], color: &str| {
        let mut s = String::new();
        for (i, (cell, w)) in cols.iter().zip(widths).enumerate() {
            let pad = " ".repeat(w - cell.chars().count());
            match i {
                0 if !color.is_empty() => s += &format!("{color}{cell}{RESET}{pad}  "),
                // Numbers are right-aligned, text left-aligned.
                2..=5 | 7 => s += &format!("{pad}{cell}  "),
                _ => s += &format!("{cell}{pad}  "),
            }
        }
        s.trim_end().to_string()
    };
    let _ = writeln!(out, "{}", line(HEADER, ""));
    for (row, r) in cells.iter().zip(rows) {
        let color = match r.status {
            Status::Regression => RED,
            Status::Improvement => GREEN,
            Status::Inconclusive | Status::Invalid => YELLOW,
            _ => DIM,
        };
        let _ = writeln!(out, "{}", line(row.each_ref().map(String::as_str), color));
        for n in &r.notes {
            let _ = writeln!(out, "    {DIM}- {}{RESET}", printable(&n.message));
        }
    }
}
