//! GitHub-flavored Markdown for step summaries and pull request comments.

use std::fmt::Write;

use r8n_core::Report;
use r8n_core::report::{ComparabilityStatus, MetricComparison, RunInfo, Status};

use super::{
    Context, change_cell, confidence_cell, counts, current_cell, gate_cell, gate_counts,
    gate_policy, multiple_tests_hint, p_cell, printable, rows, summary_cell, threshold_cell, word,
};

pub fn render(report: &Report, context: &Context) -> String {
    let mut out = String::new();
    let g = &report.gate;
    let verdict = if g.passed { "✅ PASS" } else { "❌ FAIL" };
    let detail = match gate_counts(g) {
        s if s.is_empty() => s,
        s => format!(" — {s}"),
    };
    let _ = writeln!(out, "## Performance: {verdict}{detail}\n");
    let _ = writeln!(
        out,
        "{} → {}\n",
        run(&context.baseline, &report.baseline),
        run(&context.current, &report.current)
    );
    comparability(&mut out, report);
    let _ = writeln!(out, "{}\n", counts(report));

    let listed = rows(report, false);
    if !listed.is_empty() {
        table(&mut out, report, &listed);
    }
    if let Some(hint) = multiple_tests_hint(report) {
        let _ = writeln!(out, "> [!NOTE]\n> {}\n", escape(&hint));
    }
    let quiet = rows(report, true);
    if context.show_all && !quiet.is_empty() {
        let _ = writeln!(
            out,
            "<details><summary>Unchanged and ignored ({})</summary>\n",
            quiet.len()
        );
        table(&mut out, report, &quiet);
        let _ = writeln!(out, "</details>\n");
    }

    let config = match &context.config {
        Some(c) => format!(" · config: {}", code(c)),
        None => String::new(),
    };
    let _ = writeln!(
        out,
        "<sub>gate: {}{config} · r8n {}</sub>",
        gate_policy(g),
        report.r8n_version
    );
    out
}

fn run(name: &str, info: &RunInfo) -> String {
    let id = code(info.revision.as_deref().unwrap_or(name));
    match &info.branch {
        Some(b) => format!("{id} ({})", code(b)),
        None => id,
    }
}

fn comparability(out: &mut String, report: &Report) {
    let c = &report.comparability;
    let unchecked: Vec<String> = c.unchecked.iter().map(|k| code(k)).collect();
    let unchecked = unchecked.join(", ");
    match c.status {
        ComparabilityStatus::Same => {}
        ComparabilityStatus::Differs => {
            let _ = writeln!(
                out,
                "> [!WARNING]\n> **These runs are not comparable: the environment differs.** \
                 Changes may come from the machine, not the code. Confidence is capped at low.\n>"
            );
            for d in &c.differences {
                let _ = writeln!(
                    out,
                    "> - {}: {} → {}",
                    code(&d.key),
                    code(&d.baseline),
                    code(&d.current)
                );
            }
            if !c.unchecked.is_empty() {
                let _ = writeln!(out, "> - not recorded on both sides: {unchecked}");
            }
            let _ = writeln!(out);
        }
        ComparabilityStatus::Unknown => {
            let _ = writeln!(
                out,
                "> [!NOTE]\n> Environment not recorded on both sides for {unchecked}, so comparability cannot be checked.\n"
            );
        }
    }
}

fn table(out: &mut String, report: &Report, rows: &[&MetricComparison]) {
    let _ = writeln!(
        out,
        "| Status | Benchmark | Metric | Baseline | Current | Change | Threshold | Confidence | p | Gate |\n\
         |---|---|---|--:|--:|--:|--:|---|--:|---|"
    );
    for r in rows {
        let icon = match r.status {
            Status::Regression => "🔴 ",
            Status::Improvement => "🟢 ",
            Status::Inconclusive | Status::Invalid => "🟡 ",
            _ => "",
        };
        let gate = match gate_cell(&report.gate, &r.key) {
            "FAIL" => "**FAIL**",
            other => other,
        };
        let _ = writeln!(
            out,
            "| {icon}{} | {} | {} | {} | {} | {} | {} | {} | {} | {gate} |",
            word(&r.status),
            code(&r.key.benchmark),
            code(&r.key.metric),
            escape(&summary_cell(r.baseline.as_ref(), &r.unit)),
            escape(&current_cell(r)),
            escape(&change_cell(r.change, &r.unit)),
            escape(&threshold_cell(r)),
            confidence_cell(r.confidence),
            p_cell(r),
        );
    }
    let _ = writeln!(out);

    let mut any = false;
    for r in rows {
        for n in &r.notes {
            let _ = writeln!(
                out,
                "- {} {}: {}",
                code(&r.key.benchmark),
                code(&r.key.metric),
                escape(&n.message)
            );
            any = true;
        }
    }
    if any {
        let _ = writeln!(out);
    }
}

/// Characters that could start Markdown or HTML syntax, a table cell or a
/// mention, as entities. Names and units come from result files, which may
/// come from anyone's pull request.
fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in printable(s).chars() {
        if "&<>|*_`[]\\@#~$:".contains(c) {
            let _ = write!(out, "&#{};", c as u32);
        } else {
            out.push(c);
        }
    }
    out
}

/// A code span; HTML when the text holds something a span cannot.
fn code(s: &str) -> String {
    let s = printable(s);
    if s.trim() != s || s.is_empty() || s.contains(['`', '|', '\\']) {
        format!("<code>{}</code>", escape(&s))
    } else {
        format!("`{s}`")
    }
}

#[cfg(test)]
mod tests {
    use super::{code, escape};

    #[test]
    fn names_cannot_inject_markup() {
        assert_eq!(code("parse[utf8]/*"), "`parse[utf8]/*`");
        assert_eq!(code("a|b`c"), "<code>a&#124;b&#96;c</code>");
        assert_eq!(code("x\n## y"), "`x\u{fffd}## y`");
        assert_eq!(
            escape("<img> @user [a](b)"),
            "&#60;img&#62; &#64;user &#91;a&#93;(b)"
        );
    }
}
