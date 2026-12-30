#!/usr/bin/env bash
# Is the working tree slower than BASE_REF? Builds both, measures them in turn
# on this machine and lets r8n decide. What fails the gate is measured a second
# time, and only what fails again counts.
#
# Exit code: 0 passed, 1 regression, 2 anything else (a build or a benchmark
# failed, environments differ, ...). A change that is large but too noisy to
# judge is "inconclusive" and passes; add --fail-on inconclusive to r8n compare
# below to be strict.
#
#   examples/ci/compare-refs.sh origin/main
#
# Needs git, jq and hyperfine 1.18 or newer. Environment: ROUNDS (default 10)
# and R8N (the r8n to use, default r8n). Results are left in target/bench, which
# git should ignore. As it stands it benchmarks r8n itself; for your project change the three marked
# functions and nothing else.
set -euo pipefail

if (($# != 1)); then
    echo "usage: compare-refs.sh BASE_REF" >&2
    exit 2
fi
base_ref=$1
rounds=${ROUNDS:-10}
r8n=${R8N:-r8n}

for tool in "$r8n" jq hyperfine; do
    command -v "$tool" > /dev/null || { echo "error: $tool is not installed" >&2; exit 2; }
done

# Only r8n's verdict may end in exit code 1. Whatever else stops the script,
# a failed build for example, must not look like a regression.
judged=no
base=
# shellcheck disable=SC2329 # called by the trap
finish() {
    local code=$?
    if [[ -n $base ]]; then
        git worktree remove --force "$base" || true
        rmdir "$(dirname "$base")" || true
    fi
    if ((code != 0)) && [[ $judged == no ]]; then
        echo "error: compare-refs.sh stopped before there was a verdict" >&2
        code=2
    fi
    exit "$code"
}
trap finish EXIT

cd "$(git rev-parse --show-toplevel)"
root=$PWD
out=$root/target/bench

# --- your project: build the checkout in the current directory ---------------
build() {
    cargo build --release --locked --quiet
}

# --- your project: create input files in $out, once, for both sides ----------
prepare() {
    awk 'BEGIN {
        printf "{\"schema_version\": 1, \"measurements\": ["
        for (i = 0; i < 3000; i++) {
            printf "%s{\"benchmark\": \"b%d\", \"metric\": \"duration\", \"unit\": \"ms\", \"direction\": \"lower_is_better\", \"samples\": [", (i ? "," : ""), i
            for (j = 0; j < 20; j++) printf "%s%d.%d", (j ? "," : ""), 100 + (i * j) % 7, j
            printf "]}"
        }
        print "]}"
    }' > "$out/input.json"
}

# --- your project: measure the checkout $1 once, write JSON to $2 ------------
# Name every benchmark with -n: without it the command line is the name, and
# the two checkouts have different paths. Both use the same input file.
measure() {
    hyperfine -N --warmup 1 --runs 1 --export-json "$2" --style none \
        -n 'validate/large' "$1/target/release/r8n validate $out/input.json" \
        -n 'compare/large' "$1/target/release/r8n compare --no-config $out/input.json $out/input.json"
}
# -----------------------------------------------------------------------------

# Measure both sides into $out/$1. Alternate, and swap who goes first: a machine
# that slowly gets warmer or busier then affects both sides alike.
#
# Do not call this with `||` or in an `if`: bash then ignores failures inside it,
# and a benchmark that crashes in the new code would go unnoticed.
collect() {
    local dir=$out/$1 i
    mkdir -p "$dir"
    for ((i = 1; i <= rounds; i++)); do
        if ((i % 2)); then
            measure "$base" "$dir/base-$i.json"
            measure "$root" "$dir/current-$i.json"
        else
            measure "$root" "$dir/current-$i.json"
            measure "$base" "$dir/base-$i.json"
        fi
    done
    "$r8n" convert --from hyperfine --detect-env "$dir"/base-*.json \
        --revision "$(git rev-parse --short "$base_ref")" -o "$dir/base.json"
    "$r8n" convert --from hyperfine --detect-env "$dir"/current-*.json \
        --revision "$(git describe --always --dirty)" -o "$dir/current.json"
}

# Compare what is in $out/$1, with the r8n options that follow.
judge() {
    local dir=$out/$1
    shift
    "$r8n" compare "$dir/base.json" "$dir/current.json" --strict-env --show all "$@" \
        ${GITHUB_STEP_SUMMARY:+--markdown-out "$GITHUB_STEP_SUMMARY"}
}

rm -rf "$out"
mkdir -p "$out"
prepare

git rev-parse --verify --quiet "$base_ref^{commit}" > /dev/null || {
    echo "error: $base_ref is not a commit here (in CI, check out with fetch-depth: 0)" >&2
    exit 2
}
base=$(mktemp -d)/base
git worktree add --quiet --detach "$base" "$base_ref"
(cd "$base" && build)
build

collect first
status=0
judge first || status=$?
if ((status != 1)); then
    judged=yes
    exit "$status"
fi

# With many benchmarks some look slower by chance, but rarely the same ones
# twice. Everything is measured again; the rules added here make r8n judge only
# what failed the first time.
echo
echo "Measuring again to confirm:"
status=0
"$r8n" compare "$out/first/base.json" "$out/first/current.json" --format json \
    > "$out/first/report.json" || status=$?
((status == 1)) # the same verdict as above
{
    if [[ -f r8n.toml ]]; then cat r8n.toml; fi
    printf '\n[[metric]]\nmetric = "*"\nignore = true\n'
    jq -r '.gate.failing[] | "[[metric]]\nbenchmark = \(.benchmark | tojson)\nmetric = \(.metric | tojson)\nignore = false"' \
        "$out/first/report.json"
} > "$out/confirm.toml"
collect confirm
status=0
judge confirm --config "$out/confirm.toml" || status=$?
judged=yes
exit "$status"
