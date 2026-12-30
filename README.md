# r8n

> You bring the measurements. We find the regressions.

r8n (r-egressio-n) compares benchmark results from before and after a code
change and decides whether the difference is a real performance regression:
it checks which way the metric should move, whether the change is large enough
to matter, and whether it stands out from measurement noise.

A change is reported with high confidence when it is at least as large as the
threshold (default 5%) *and* a Mann-Whitney U test finds it unlikely to be noise
(default p < 0.05). With fewer than 5 samples on either side no test runs and
the result is marked low confidence, which warns but does not fail the gate
unless you say so.

r8n does not run benchmarks. It reads what [hyperfine](https://github.com/sharkdp/hyperfine),
[Criterion.rs](https://github.com/criterion-rs/criterion.rs) and
[pytest-benchmark](https://github.com/ionelmc/pytest-benchmark) write, or a small
JSON format that any tool can produce.

**Status: 0.x.** The result file (`schema_version` 1), the JSON report
(`report_version` 1) and the exit codes are meant to stay as they are; options and
the text and Markdown layout may still change.

## Install

```bash
cargo install r8n --locked                                        # from crates.io
cargo install --locked --git https://github.com/r8n-labs/r8n r8n  # latest source
```

Rust 1.92 or newer. Runs on Linux, macOS and Windows; on Windows the CPU is not
detected (see [Environments](#environments)).

## Quick start

With hyperfine 1.18 or newer. Two commands stand in for two builds of your program;
`sleep 0.06` is the slower one:

```bash
for i in 1 2 3 4 5 6 7 8 9 10; do
  hyperfine -N --runs 1 -n nap --export-json "base-$i.json" 'sleep 0.05'
  hyperfine -N --runs 1 -n nap --export-json "new-$i.json"  'sleep 0.06'
done
r8n convert --from hyperfine --detect-env base-*.json -o base.json
r8n convert --from hyperfine --detect-env new-*.json  -o new.json
r8n compare base.json new.json --strict-env
echo $?
```

```text
baseline: base.json
current:  new.json

STATUS      BENCHMARK › METRIC   BASELINE    CURRENT   CHANGE  THRESHOLD  CONF       P  GATE
regression  nap › duration      0.05852 s  0.06774 s  +15.77%         5%  high  1.1e-5  FAIL
    - baseline cv 3.2% is more than half the 5.0% threshold; noise alone may cross it

1 metric: 1 regression
FAIL  1 failing  (fail-on: regression, low-confidence: warn)
```

The last line printed is the exit code: 1, the gate failed. hyperfine's own output is
left out here. The loop takes turns between the two sides on purpose; see
[Measuring](#measuring).

The name given with `-n` is what the two files are matched by, so it must be the
same on both sides.

### In CI

[`examples/ci/compare-refs.sh`](https://github.com/r8n-labs/r8n/blob/main/examples/ci/compare-refs.sh) does the whole job
for a git repository: it builds the base revision and the working tree, measures
them in turn, converts and compares, and measures again before it reports a
regression. Copy it, change the three marked functions, and try it on a commit
against itself: `compare-refs.sh HEAD` should pass.
[`examples/github-actions/performance.yml`](https://github.com/r8n-labs/r8n/blob/main/examples/github-actions/performance.yml)
runs it for every pull request.

## Usage

```bash
r8n convert --from hyperfine out.json -o base.json    # tool output to result file
r8n compare base.json current.json   # judge every metric; exit 1 if the gate fails
r8n compare base.json current.json --format json      # the report contract (report_version 1)
r8n compare base.json current.json --markdown-out "$GITHUB_STEP_SUMMARY"  # text here, Markdown there
r8n compare base.json current.json --strict-env       # exit 2 unless the environments match
r8n validate examples/*.json         # check result files (exit 2 if any is invalid)
r8n validate --strict result.json    # also fail on warnings (unknown fields, merged keys)
r8n schema > run.v1.json             # JSON Schema of the result file
r8n schema report                    # JSON Schema of the comparison report
```

| Exit code | Meaning |
|---|---|
| 0 | The gate passed. That is not the same as "nothing got slower": see [What can pass unnoticed](#what-can-pass-unnoticed). |
| 1 | The gate failed: at least one regression (or whatever `--fail-on` says). |
| 2 | No verdict: wrong usage, an unreadable or invalid file, no metric that both files share and r8n can judge, or `--strict-env` refused. |

`r8n compare --format json` prints the report on stdout and nothing else; messages
go to stderr. With exit code 2 there is no report.

### What can pass unnoticed

By default only a regression that r8n is confident about fails the gate. These are
listed in the report, but the exit code is 0:

| Status | What happened | To make CI fail |
|---|---|---|
| `inconclusive` | The change reached the threshold, but may be noise. A real slowdown can end up here if the measurements vary a lot. | `--fail-on inconclusive` (only for changes in the bad direction). Better: more or quieter runs. |
| `missing` | The benchmark is in the baseline only: removed, renamed, or it did not run. | No option; check the JSON report, see below. |
| `invalid` | Cannot be compared, for example because the units differ. | The same. |
| `regression`, confidence `low` | Too few samples, or different environments. | `--low-confidence fail`, `--strict-env` |

If *no* metric can be compared, r8n does not pass but exits with 2.

```bash
r8n compare base.json current.json --format json > report.json   # exit 1 on a regression
jq -e '.summary.missing + .summary.invalid == 0' report.json     # exit 1 if any was lost
```

## Result file (schema v1)

```json
{
  "schema_version": 1,
  "revision": "3f2a9c1",
  "environment": { "os": "linux", "arch": "x86_64", "cpu": "AMD EPYC 7763" },
  "measurements": [
    {
      "benchmark": "parser/large_file",
      "metric": "duration",
      "unit": "ms",
      "direction": "lower_is_better",
      "samples": [181.8, 182.3, 180.9, 183.1, 181.7]
    }
  ]
}
```

Required: `schema_version`, and for every measurement `benchmark`, `metric`, `unit` and
either `samples` or a single `value`. `direction` (or `higher_is_better`) must be given
by at least one of the two files or by the configuration; r8n does not guess it.

`samples` should be independent repetitions taken under the same conditions,
preferably in the order they were taken: the statistical test that separates
real changes from noise assumes this. `r8n schema` prints the full schema with
a description of every field.

## Measuring

**Read [docs/measuring.md](https://github.com/r8n-labs/r8n/blob/main/docs/measuring.md) before you let r8n block a merge.**
r8n cannot see how the numbers were made, and careless measurements make unchanged
code look slower. In short:

- **At least 10 samples per side**, each from a run of its own. The default
  `min_samples = 5` is only the fewest the test can work with.
- **Take turns** between baseline and current, on the same quiet machine. Measuring
  one side completely and then the other mixes your change with whatever the
  machine did in between.
- **Separate processes are necessary, not sufficient.** Taking one median per process,
  as r8n does for Criterion and pytest-benchmark, removes the repetition inside a
  process. It does not make the samples independent: runs made one after the other
  still share the machine's temperature, load and caches, and more of them do
  not help.
- **Measure again** before you believe a regression, above all with many benchmarks.
- A regression about as large as the threshold is caught only half the time. To
  catch +5% reliably, set the threshold lower.

## Converting benchmark output

`r8n convert --from <TOOL> INPUT...` writes a result file. Every metric is called
`duration` and is `lower_is_better`.

| | hyperfine | Criterion.rs | pytest-benchmark |
|---|---|---|---|
| Input | `--export-json` file | `target/criterion` or `$CRITERION_HOME` | `--benchmark-json` or saved file |
| Tested with | 1.12, 1.18, 1.20, 1.21, 2.0 | 0.3.6, 0.5.1, 0.8.2 | 3.4.1, 4.0.0, 5.3.1 |
| One input gives | one sample per run | **one sample** (median per iteration) | **one sample** (`stats.median`) |
| Unit | `s` | `ns` | `s` |
| Benchmark name | the `-n` name, otherwise the command line | the id: `group/function/parameter` | the node id: `tests/test_x.py::test_y[param]` |
| Recorded by the tool | 2.x: os, arch, version, time | nothing | os, arch, cpu, python, version, commit, time |

Criterion and pytest-benchmark time thousands of iterations, but inside one
process, where they share one memory layout and one moment. Used as samples, they
make unchanged code look changed: with Criterion, two runs of the same binary
differed with p < 0.05 in 34% to 77% of the cases; with pytest-benchmark in 59%
to 96%. So each run counts once, and you repeat the run at least 10 times,
alternating with the other side ([recipe](https://github.com/r8n-labs/r8n/blob/main/docs/measuring.md#recipe-criterionrs-or-pytest-benchmark-alternating)),
and pass all outputs of one side to one `convert`:

```bash
r8n convert --from criterion --detect-env crit/base-* -o base.json
r8n convert --from pytest-benchmark --detect-env py/base-*.json -o base.json
```

**Names** are what `compare` and `[[metric]]` patterns match, so they are taken
from the tool unchanged and are part of r8n's contract. Keep them stable:

- hyperfine: use `-n`. Without it the name is the command line, and
  `./base/app` and `./pr/app` are two different benchmarks. With `-L`/`-P`, put the
  parameter in the name (`-n 'sort {size}'`); two results with one name are an error.
- pytest-benchmark: run pytest from the same rootdir and give parameters explicit
  `ids` when their values are objects.
- Criterion: an output directory keeps results of benchmarks that no longer
  exist or were filtered out, so start from an empty one.

Several inputs must be separate runs of the same code on the same machine. The
same measurements given twice, different recorded environments or different
recorded commits are errors. Use one hyperfine version on both sides: 2.x runs
commands without a shell by default and 1.x with one (`-N` makes them agree).
Only wall-clock time is converted, not hyperfine's memory or CPU counters, nor
Criterion's throughput or custom measurements (a custom `Measurement` would be
mislabelled as nanoseconds; do not convert those).

## Environments

Timings from different machines are not comparable, so r8n compares the
`environment` of both files (`os`, `arch` and `cpu` unless configured otherwise):

| Environments | By default | With `--strict-env` |
|---|---|---|
| same | normal verdict | normal verdict |
| different | warning; regressions are marked low confidence, **so the gate passes** | exit 2, no verdict |
| not recorded | notice; verdict and gate as usual | exit 2, no verdict |

- **In CI, use `--strict-env`** together with `convert --detect-env`. Otherwise a
  pull request that lands on a different runner type passes whatever it does.
  Exit 2 then means "measure again", not "slower".
- Best is to measure both sides in the same job, as `compare-refs.sh` does.
  Hosted runners of one label have different CPUs ([six in 100
  jobs](https://github.com/r8n-labs/r8n/blob/main/docs/measuring.md#github-hosted-runners)), so a baseline stored by an earlier job will
  often be refused.
- Leave it out for a quick look at files from different machines.
- To fail on a regression even across machines, use `--low-confidence fail`; to
  compare different CPUs on purpose, set `must_match = ["os", "arch"]`.

`--detect-env` describes the machine r8n runs on, so convert where you measured;
if the tool recorded something else, r8n refuses. It uses one spelling everywhere
(`macos`, `aarch64`) and the name the CPU reports itself, without clock speed or
core count: `AMD EPYC 7763 64-Core Processor`, `Apple M1 Pro`, and on Arm Linux
the ids `arm 0x41/0xd0c`. `cpu_count` is recorded for information. On Windows the
CPU is not detected; state it, for example with `--env "cpu=$env:PROCESSOR_IDENTIFIER"`
in PowerShell. `--env KEY=VALUE` always wins.
A matching CPU name does not prove equal conditions: other load, power mode and
virtual machine size are invisible to r8n.

## Configuration

Optional. `r8n compare` reads `r8n.toml` from the current directory, or the file
given with `--config`. [`examples/compare/r8n.toml`](https://github.com/r8n-labs/r8n/blob/main/examples/compare/r8n.toml)
is a commented example.

```toml
[defaults]
threshold = "5%"
alpha = 0.05
min_samples = 5

[gate]
fail_on = "regression"      # regression | inconclusive | never
low_confidence = "warn"     # warn | fail

[environment]
must_match = ["os", "arch", "cpu"]

[[metric]]                  # one measurement is normal here, so let it fail the gate
metric = "binary_size"
threshold = "1%"
low_confidence = "fail"

[[metric]]
benchmark = "synth/*"
metric = "worst_slack"
direction = "higher_is_better"
threshold_abs = 0.05        # in the metric's unit, for values near zero

[[metric]]
benchmark = "network/*"
ignore = true
```

A `[[metric]]` rule needs `benchmark`, `metric` or both, and can also set
`alpha`, `min_samples`, `min_abs_change` and `fail_on`.

- **Precedence**, for each setting separately: command-line flag, then the *last*
  matching `[[metric]]` rule that sets it, then `[defaults]` / `[gate]`, then the
  built-in default. Put general rules first and exceptions after them. A more
  specific pattern does not win by itself; position decides.
- **Patterns** match the whole name, case-sensitively. `*` is any run of
  characters including `/`, `?` is exactly one character, and everything else is
  literal, so `test_parse[utf8]` means what it says.
- `low_confidence = "fail"` changes what happens, not what is known: the report
  still says `low`.
- `direction` overrides the result files, with a note if they disagree.
- Unknown settings are errors; a rule that matches nothing is a warning.

## What r8n does not do

- Run benchmarks, keep a history or draw charts.
- Notice bad measurements (see [Measuring](#measuring)) or correct for testing many
  metrics at once.
- Convert units: `ms` against `s` is `invalid`, not compared.
- Give a confidence interval for the size of a change.
- Fail when some of the benchmarks disappear ([details](#what-can-pass-unnoticed)).
- Read hyperfine's memory and CPU counters, or Criterion's throughput and custom
  measurements.

## Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
.github/smoke.sh target/debug/r8n     # the binary from the outside
```

| Path | Contents |
|---|---|
| `crates/r8n-core` | Library: result model, validation, statistics, comparison. No I/O. |
| `crates/r8n-cli` | The `r8n` binary. |
| `docs/` | How to measure. |
| `examples/` | Sample result files, a complete regression check, a GitHub Actions workflow. |
| `scripts/` | Generator of the SciPy reference values used in tests. |

## License

Licensed under either of [Apache License, Version 2.0](https://github.com/r8n-labs/r8n/blob/main/LICENSE-APACHE) or
[MIT license](https://github.com/r8n-labs/r8n/blob/main/LICENSE-MIT) at your option.

<!-- CI check: a change without effect on performance -->
