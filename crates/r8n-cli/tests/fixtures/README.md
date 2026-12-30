Output of the real tools, measured on an Apple M1 Pro; file and directory names
are tool versions.

- `hyperfine/`: `hyperfine --runs 3 -n nap 'sleep 0.01' 'sleep 0.02'`; `e2e-*` are
  10 runs of `sleep 0.05` (base, same; 1.20.0) and `sleep 0.07` (slower; 2.0.0).
- `criterion/`: the `new` directories of one `cargo bench`, without `tukey.json`.
- `pytest-benchmark/`: `--benchmark-json`; `saved.json` is from `--benchmark-save`.
  Edited: host and project name replaced, CPU flags removed.
