# r8n-core

The library behind [r8n](https://crates.io/crates/r8n), which decides whether the
difference between two benchmark results is a real performance regression. It holds
the result file model and its validation, the statistics and the comparison, and does
no I/O.

```rust
use r8n_core::{Policy, compare, parse_run};

let result = |samples: &str| {
    parse_run(&format!(
        r#"{{"schema_version": 1, "measurements": [{{"benchmark": "parse", "metric": "duration",
            "unit": "ms", "direction": "lower_is_better", "samples": {samples}}}]}}"#
    ))
};
let baseline = result("[100, 101, 99, 100.5, 99.5]").unwrap().run;
let current = result("[110, 111, 109, 110.5, 109.5]").unwrap().run;
let report = compare(&baseline, &current, &Policy::default());
assert!(!report.gate.passed);
```

Most people want the command-line tool. The Rust API may change in any 0.x release;
the JSON formats are versioned separately.

Licensed under either of Apache License, Version 2.0 or MIT license at your option.
