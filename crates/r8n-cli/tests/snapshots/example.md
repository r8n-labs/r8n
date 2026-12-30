## Performance: ❌ FAIL — 2 failing, 1 warned (low confidence)

`a1b2c3d` (`main`) → `3f2a9c1` (`feature/fast-parser`)

7 metrics: 3 regressions, 1 improvement, 1 new, 1 unchanged, 1 ignored

| Status | Benchmark | Metric | Baseline | Current | Change | Threshold | Confidence | p | Gate |
|---|---|---|--:|--:|--:|--:|---|--:|---|
| 🔴 regression | `app/release` | `size` | 4194304 B | 4276224 B | +1.95% | 1% | low | - | **FAIL** |
| 🔴 regression | `parser/large_file` | `duration` | 182.1 ms | 196.1 ms | +7.69% | 5% | high | 1.1e-5 | **FAIL** |
| 🔴 regression | `http/users` | `throughput` | 1520 req/s | 1418 req/s | -6.71% | 5% | low | - | warn |
| 🟢 improvement | `alloc/small` | `duration` | 91.20 ns | 84.10 ns | -7.79% | 5% | high | 0.0079 | - |
| new | `parser/streaming` | `duration` | - | 12.50 ms | - | 5% | - | - | - |

- `app/release` `size`: 1 baseline and 1 current samples; a statistical test needs 5 on each side, so this is judged by threshold only
- `http/users` `throughput`: 1 baseline and 1 current samples; a statistical test needs 5 on each side, so this is judged by threshold only

<details><summary>Unchanged and ignored (2)</summary>

| Status | Benchmark | Metric | Baseline | Current | Change | Threshold | Confidence | p | Gate |
|---|---|---|--:|--:|--:|--:|---|--:|---|
| unchanged | `parser/large_file` | `peak_memory` | 81.20 MB | 82.00 MB | +0.99% | 10% | - | - | - |
| ignored | `legacy/xml` | `duration` | 40.10 ms | - | - | 5% | - | - | - |

</details>

<sub>gate: fail-on: regression, low-confidence: warn; 1 metric overrides this · config: `examples/compare/r8n.toml` · r8n <version></sub>
