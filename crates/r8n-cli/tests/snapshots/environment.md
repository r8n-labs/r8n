## Performance: ✅ PASS — 2 warned (low confidence)

`crates/r8n-core/tests/golden/environment/baseline.json` → `crates/r8n-core/tests/golden/environment/current.json`

> [!WARNING]
> **These runs are not comparable: the environment differs.** Changes may come from the machine, not the code. Confidence is capped at low.
>
> - `cpu`: `AMD EPYC 7763` → `Intel Xeon 8370C`
> - not recorded on both sides: `arch`

3 metrics: 2 regressions, 1 improvement

| Status | Benchmark | Metric | Baseline | Current | Change | Threshold | Confidence | p | Gate |
|---|---|---|--:|--:|--:|--:|---|--:|---|
| 🔴 regression | `abs/beyond` | `slack` | -0.02000 ns | -0.1700 ns | -750.00% | 5% | low | - | warn |
| 🔴 regression | `abs/tested` | `slack` | -0.02000 ns | -0.1700 ns | -750.00% | 5% | low | 0.0079 | warn |
| 🟢 improvement | `abs/within` | `slack` | 0.01000 ns | 0.02000 ns | +100.00% | 5% | low | - | - |

- `abs/beyond` `slack`: 1 baseline and 1 current samples; a statistical test needs 5 on each side, so this is judged by threshold only
- `abs/beyond` `slack`: the runs differ in environment (see comparability); the change may come from the machine, not the code
- `abs/tested` `slack`: baseline cv 39.5% is more than half the 5.0% threshold; noise alone may cross it
- `abs/tested` `slack`: current cv 4.7% is more than half the 5.0% threshold; noise alone may cross it
- `abs/tested` `slack`: the runs differ in environment (see comparability); the change may come from the machine, not the code
- `abs/within` `slack`: 1 baseline and 1 current samples; a statistical test needs 5 on each side, so this is judged by threshold only
- `abs/within` `slack`: the runs differ in environment (see comparability); the change may come from the machine, not the code

<sub>gate: fail-on: regression, low-confidence: warn · r8n <version></sub>
