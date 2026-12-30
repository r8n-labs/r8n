# Measuring so that the verdict means something

r8n sees numbers, not how they were made. Its statistical test assumes that the
samples are **independent** and were taken **under the same conditions** on both
sides. When that does not hold, p-values come out too small and unchanged code
can be reported as a regression with high confidence. r8n cannot detect this.

In short:

1. Measure both sides on the same machine, in the same session.
2. Alternate them: one run of the baseline, one of the current version, and so on.
3. Take at least 10 runs per side, each a process of its own.
4. Keep the machine quiet, and the same for both sides.
5. When something regresses, measure it again before you believe it.

[`examples/ci/compare-refs.sh`](../examples/ci/compare-refs.sh) does all of this
except the fourth.

## Order: alternate

If you measure one side completely and then the other, everything that changed on
the machine in between (temperature, clock speed, a background job) is counted as
an effect of your code.

We compared programs with identical copies of themselves on an Apple M1 Pro in
normal desktop use, 10 runs per side, with hyperfine. By chance alone about 5% of
the results would have p < 0.05:

| Program | Order | p < 0.05 | Comparisons with a false regression |
|---|---|---|---|
| a small command | blocks of 10 | 10 of 40 | 1 of 40 |
| | alternating | 0 of 40 | 0 of 40 |
| [hexyl](https://github.com/sharkdp/hexyl), 2 benchmarks | blocks of 10 | 16 of 40 | 1 of 20 |
| | alternating | 0 of 40 | 0 of 20 |

These are two programs on one machine. They show that the effect is real, not how
large it is for you.

Alternating spreads *slow* changes over both sides. It does not help against
something that hits one side only, such as different build flags, a cold file
cache for whichever runs first, or a job that starts in the middle of one run.
Swap who goes first in every round, as the script does.

## Independence: more numbers are not more evidence

**Inside one process**, repetitions share one memory layout, one cache state and
one moment in time. They agree with each other more than two separate runs would.
With every inner timing used as a sample, two runs of the *same* code differed
with p < 0.05 in 34% to 77% of the pairs (Criterion) and 59% to 96%
(pytest-benchmark). That is why `r8n convert` takes one number, the median, from
each Criterion or pytest-benchmark run.

**One median per process does not make samples independent by itself.** It removes
the repetition inside a process and nothing else. Ten medians collected one after
the other still share:

- the machine's state during those minutes: temperature, clock speed, other load
- one build: the same binary has the same code layout every time, and an unrelated
  edit can shift that layout and the timing with it. After we edited one function of
  [quick-xml](https://github.com/tafia/quick-xml), two benchmarks that never call it
  moved by +3.0% and -3.5%, both with p = 0.00001, although the runs alternated and
  gave one median each
- caches outside the process: page cache, `.pyc` files, a database that is warm

So collecting more medians the same way can make a wrong answer look *more*
certain. What helps is alternating the two sides, so that both see the same
conditions. What remains, above all the effect of one particular build, is what
the threshold is for: do not set it below the differences you see when you compare
a commit with itself.

## System load

- Close what you can, and do not build or test on the machine while measuring.
  On a laptop, use mains power and no power-saving mode.
- Do not run benchmarks in parallel with each other.
- Discard the first run or use a warm-up (`hyperfine --warmup 1`).
- Shared CI machines are noisy, and you cannot see the neighbours. Measure
  both sides in one job; then most of it affects both alike.
- `cv` in the JSON report (standard deviation / mean) tells how noisy a benchmark
  is. r8n adds a note when it exceeds half the threshold. Then take more runs, make
  the benchmark longer, or raise its threshold.

**Check your setup first**: compare a commit with itself a few times
(`compare-refs.sh HEAD`). If that reports regressions, fix the measurement before
you gate anything on it.

## GitHub-hosted runners

The same label gives different machines. In the logs of 108 `ubuntu-latest` jobs
of one public project (six workflow runs on 29 December 2026) there were seven
CPU models, and the most common one had 27 of the jobs:

| Jobs | CPU |
|---|---|
| 27 | AMD EPYC 9V45 96-Core Processor |
| 26 | AMD EPYC 9V74 80-Core Processor |
| 22 | AMD EPYC 7763 64-Core Processor |
| 16 | INTEL(R) XEON(R) PLATINUM 8573C |
| 8 | Intel(R) Xeon(R) 6975P-C |
| 5 | Intel(R) Xeon(R) Platinum 8370C CPU @ 2.80GHz |
| 4 | Intel(R) Xeon(R) 6973P-C |

A baseline stored by an earlier job was therefore usually measured on another CPU,
and `--strict-env` would refuse it. The shares change over time. Measure both
sides in the same job, or use a runner of your own.

## How many samples

At least 10 per side. `min_samples = 5` is only the point below which no test is
made. In simulations with 5% noise and independent samples:

| True change | Caught with 5 per side | with 10 |
|---|---|---|
| +10% | 62% | 94% |

A regression exactly as large as the threshold is caught about half the time, however
many samples you take, because the measured median lands on either side of it. To
catch +5% reliably, set the threshold lower than 5%, if your noise allows it.

These figures come from simulated data (`cargo run --release -p r8n-core --example
mwu_study`). Real measurements are not perfectly independent, so expect somewhat worse.

## Many benchmarks

Every metric is judged on its own, so with many of them some look worse by chance.
In simulations with 100 metrics, 10 samples and 5% noise, 67% of the comparisons
had at least one false regression. Counting only what regressed in two separate
measurements reduced that to 1%, and found 89% instead of 94% of the real +10%
regressions. `compare-refs.sh` measures again when the gate fails. It costs time
only when something looks wrong.

## Recipe: Criterion.rs or pytest-benchmark, alternating

Both tools measure one checkout at a time, so keep the baseline in a second one:

```bash
git worktree add --detach ../base origin/main
out=$PWD/target/bench; mkdir -p "$out"

measure() { (cd "$1" && CRITERION_HOME=$2 cargo bench); }

for i in 1 2 3 4 5 6 7 8 9 10; do
  if [ $((i % 2)) = 0 ]; then
    measure ../base "$out/base-$i"; measure . "$out/current-$i"
  else
    measure . "$out/current-$i"; measure ../base "$out/base-$i"
  fi
done

r8n convert --from criterion --detect-env "$out"/base-* -o base.json
r8n convert --from criterion --detect-env "$out"/current-* -o current.json
r8n compare base.json current.json --strict-env
git worktree remove ../base
```

This is for Criterion. For pytest-benchmark, use `--from pytest-benchmark` in both
`convert` lines and this function:

```bash
measure() { (cd "$1" && python -m pytest --benchmark-json="$2"); }
```

- `origin/main` is what you compare with; any commit will do, `HEAD` for example if
  your change is not committed yet.

- In a CI script, put `set -e` at the top, so that a benchmark run that fails stops the
  job. Otherwise its benchmarks may only show up as `missing`, which does not fail the gate.
- Start with an empty `$out`: Criterion directories keep old results.
- Ten complete runs take ten times as long. Select benchmarks
  (`cargo bench --bench NAME -- FILTER`, `pytest -k`) and shorten each run
  (`-- --warm-up-time 1 --measurement-time 2`); the number of runs matters more than
  the length of each.
- pytest must import the code of the checkout it runs in. If your package is
  installed with `pip install -e .`, both checkouts import the same code and the
  comparison shows nothing. Use one virtual environment per checkout.

## What a verdict does and does not say

- `regression`, confidence `high`: the median got worse by at least the threshold,
  and samples like these would be unlikely (p < alpha) if both versions behaved the
  same, *given* independent samples. It is not the probability that the code is slower.
- `unchanged`: the measured change is below the threshold. It is not proof that
  nothing changed.
- `inconclusive`: the change is large enough, but may be noise. It passes the gate by
  default. Measure again with more runs.
- r8n gives no confidence interval for the size of the change.
