# /// script
# requires-python = ">=3.12"
# dependencies = ["scipy==1.16.3", "numpy==2.3.5"]
# ///
"""Reference values for the Mann-Whitney U test, computed by SciPy.

    uv run scripts/gen_mwu_fixtures.py > crates/r8n-core/tests/fixtures/mwu/scipy.json

r8n documents its own rule for choosing a method (exact when neither side has
more than 20 samples and nothing is tied), so the method is passed to SciPy
explicitly instead of relying on its `auto`, whose rule differs.
"""

import json
import sys

import numpy as np
import scipy
from scipy.stats import mannwhitneyu

rng = np.random.default_rng(20261222)
cases = []


def add(name, x, y):
    x, y = [float(v) for v in x], [float(v) for v in y]
    tied = len(set(x + y)) < len(x) + len(y)
    exact = not tied and max(len(x), len(y)) <= 20
    # U is reported for `y` (the current run), so y goes first.
    r = mannwhitneyu(
        y, x, alternative="two-sided", use_continuity=True,
        method="exact" if exact else "asymptotic",
    )
    cases.append({
        "name": name, "x": x, "y": y, "u": float(r.statistic),
        "p": float(r.pvalue),
        "method": "exact" if exact else "normal_approximation",
    })


# Exact: every pair of these sizes, at no, moderate and large shift.
for nx in (1, 2, 3, 5, 8, 10, 20):
    for ny in (1, 2, 4, 5, 10, 13, 20):
        for shift in (0, 1, 3):
            add(f"exact {nx}x{ny} shift {shift}", rng.normal(100, 1, nx).round(6),
                rng.normal(100 + shift, 1, ny).round(6))
for n in (2, 3, 4, 5, 10, 20):
    add(f"separated {n}x{n}", range(n), range(100, 100 + n))
    add(f"separated reversed {n}x{n}", range(100, 100 + n), range(n))
add("p clipped to 1", [1, 4], [2, 3])

# Just past the exact limit on either side.
add("21x20", rng.normal(0, 1, 21), rng.normal(0.8, 1, 20))
add("5x21", rng.normal(0, 1, 5), rng.normal(0.8, 1, 21))

# Ties: coarse rounding, ties within one side only, and nearly constant data.
for n in (3, 5, 10, 20, 50):
    for digits in (0, 1):
        for shift in (0, 1, 2):
            add(f"rounded {n} digits {digits} shift {shift}",
                rng.normal(100, 1, n).round(digits),
                rng.normal(100 + shift, 1, n).round(digits))
add("constant sides", [100] * 5, [110] * 5)
add("one odd value", [1] * 10, [1] * 9 + [2])
add("ties inside x only", [1, 1, 2, 5, 9], [3, 4, 6, 7, 8])
add("negative and zero", [-0.2, -0.1, 0, 0, 0.1], [-0.3, 0, 0.1, 0.2, 0.4])

# Large and unbalanced samples, down to very small p.
for nx, ny in ((30, 30), (100, 100), (25, 400), (1000, 1000)):
    for shift in (0, 0.2, 1, 3):
        add(f"large {nx}x{ny} shift {shift}", rng.normal(0, 1, nx).round(4),
            rng.normal(shift, 1, ny).round(4))
add("skewed", rng.lognormal(0, 1, 40), rng.lognormal(0.5, 1, 60))

json.dump({"scipy": scipy.__version__, "numpy": np.__version__, "cases": cases}, sys.stdout)
print()
