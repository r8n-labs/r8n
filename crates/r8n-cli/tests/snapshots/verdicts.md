## Performance: ❌ FAIL — 2 failing, 1 warned (low confidence)

`a1b2c3d` (`main`) → `3f2a9c1`

16 metrics: 3 regressions, 2 inconclusive, 5 invalid, 2 improvements, 1 missing, 1 new, 2 unchanged

| Status | Benchmark | Metric | Baseline | Current | Change | Threshold | Confidence | p | Gate |
|---|---|---|--:|--:|--:|--:|---|--:|---|
| 🔴 regression | `regression/high` | `m` | 181.8 ms | 196.0 ms | +7.81% | 5% | high | 0.0079 | **FAIL** |
| 🔴 regression | `regression/higher-is-better` | `m` | 196.0 req/s | 181.8 req/s | -7.24% | 5% | high | 0.0079 | **FAIL** |
| 🔴 regression | `regression/low-few-samples` | `m` | 100.0 ms | 110.0 ms | +10.00% | 5% | low | - | warn |
| 🟡 inconclusive | `inconclusive/noisy` | `m` | 100.0 ms | 110.0 ms | +10.00% | 5% | - | 0.4206 | - |
| 🟡 inconclusive | `inconclusive/shape-change` | `m` | 100.0 ms | 106.0 ms | +6.00% | 5% | - | 0.0282 | - |
| 🟡 invalid | `invalid/direction-conflict` | `m` | 100.0 ms | 150.0 ms | +50.00% | 5% | - | - | - |
| 🟡 invalid | `invalid/no-direction` | `m` | 100.0 ms | 150.0 ms | +50.00% | 5% | - | - | - |
| 🟡 invalid | `invalid/overflow` | `m` | -1.700e308 x | 1.700e308 x | - | 5% | - | - | - |
| 🟡 invalid | `invalid/unit` | `m` | 100.0 ms | 0.1000 (other unit) | - | 5% | - | - | - |
| 🟡 invalid | `invalid/zero-baseline` | `m` | 0 count | 3.000 count | +3.000 count | 5% | - | - | - |
| 🟢 improvement | `improvement/high` | `m` | 196.0 ms | 181.8 ms | -7.24% | 5% | high | 0.0079 | - |
| 🟢 improvement | `unstable/sign-change` | `m` | -0.02000 ns | 0.03000 ns | +250.00% | 5% | low | - | - |
| missing | `missing` | `m` | 40.10 ms | - | - | 5% | - | - | - |
| new | `new` | `m` | - | 12.50 ms | - | 5% | - | - | - |

- `regression/low-few-samples` `m`: 1 baseline and 1 current samples; a statistical test needs 5 on each side, so this is judged by threshold only
- `inconclusive/noisy` `m`: baseline cv 11.5% is more than half the 5.0% threshold; noise alone may cross it
- `inconclusive/noisy` `m`: current cv 8.5% is more than half the 5.0% threshold; noise alone may cross it
- `inconclusive/shape-change` `m`: baseline cv 35.2% is more than half the 5.0% threshold; noise alone may cross it
- `inconclusive/shape-change` `m`: current cv 35.4% is more than half the 5.0% threshold; noise alone may cross it
- `inconclusive/shape-change` `m`: the median moved one way but the samples as a whole moved the other; the distribution changed shape, look at the raw samples
- `invalid/direction-conflict` `m`: baseline says lower&#95;is&#95;better but current says higher&#95;is&#95;better
- `invalid/no-direction` `m`: neither run says whether lower or higher is better; r8n does not guess
- `invalid/overflow` `m`: the difference of the medians is too large to represent
- `invalid/unit` `m`: baseline unit "ms" differs from current unit "s"; r8n does not convert units
- `invalid/zero-baseline` `m`: baseline median is 0, so a relative change is undefined; use an absolute threshold for this metric
- `unstable/sign-change` `m`: the median changed sign (-0.02 → 0.03); a relative change means little here, consider an absolute threshold
- `unstable/sign-change` `m`: 1 baseline and 1 current samples; a statistical test needs 5 on each side, so this is judged by threshold only

<sub>gate: fail-on: regression, low-confidence: warn · r8n <version></sub>
