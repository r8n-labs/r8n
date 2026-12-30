#!/usr/bin/env bash
# Checks an r8n binary from the outside, on the machine it runs on: exit codes,
# what goes to stdout and stderr, and --detect-env. Run from the repository root:
#
#   .github/smoke.sh target/release/r8n
set -euo pipefail

r8n=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
main=examples/compare/main.json
pr=examples/compare/pr.json
raw=crates/r8n-cli/tests/fixtures/hyperfine/e2e-base.json
slower=crates/r8n-cli/tests/fixtures/hyperfine/e2e-slower.json

# expect CODE COMMAND...: output is kept in $tmp/out and $tmp/err
expect() {
    local want=$1 got=0
    shift
    "$@" > "$tmp/out" 2> "$tmp/err" || got=$?
    if [[ $got != "$want" ]]; then
        echo "FAILED: exit $got, expected $want: $*"
        cat "$tmp/out" "$tmp/err"
        exit 1
    fi
    echo "ok: exit $got: ${*:2}"
}

"$r8n" --version
expect 0 "$r8n" validate examples/basic.json examples/minimal.json examples/soc-timing.json
expect 0 "$r8n" compare "$main" "$main"
expect 1 "$r8n" compare "$main" "$pr"
expect 1 "$r8n" compare "$main" "$pr" --format json
[[ $(head -c 1 "$tmp/out") == "{" && ! -s $tmp/err ]] # nothing but JSON
expect 2 "$r8n" compare "$main" no-such-file.json
[[ ! -s $tmp/out ]]
expect 2 "$r8n" compare "$main"
expect 2 "$r8n" compare "$main" examples/soc-timing.json # nothing in common
"$r8n" schema report | head -n 1 > /dev/null

# What the machine says about itself.
state=()
case $(uname -s) in
Linux) grep -m 1 -E 'model name|CPU part' /proc/cpuinfo ;;
Darwin) sysctl -n machdep.cpu.brand_string ;;
*)
    # Known limit: r8n cannot name the CPU on Windows.
    echo "${PROCESSOR_IDENTIFIER:-}"
    expect 0 "$r8n" convert --from hyperfine --detect-env "$raw" -o "$tmp/unstated.json"
    grep -q 'cannot identify the CPU' "$tmp/err"
    expect 2 "$r8n" compare "$tmp/unstated.json" "$tmp/unstated.json" --strict-env
    state=(--env "cpu=${PROCESSOR_IDENTIFIER:-unknown}")
    ;;
esac
convert=("$r8n" convert --from hyperfine --detect-env ${state[@]+"${state[@]}"})
expect 0 "${convert[@]}" "$raw" -o "$tmp/base.json"
expect 0 "${convert[@]}" "$raw" -o "$tmp/again.json"
grep -E '"(os|arch|cpu|cpu_count)"' "$tmp/base.json"
cmp "$tmp/base.json" "$tmp/again.json"
expect 0 "$r8n" compare "$tmp/base.json" "$tmp/again.json" --strict-env

# The same slowdown, on this machine and on a different one. (The input is a
# hyperfine 2 file from another platform, so its os and arch are overridden.)
here=(--env "os=$(sed -n 's/.*"os": "\(.*\)".*/\1/p' "$tmp/base.json")"
    --env "arch=$(sed -n 's/.*"arch": "\(.*\)".*/\1/p' "$tmp/base.json")")
expect 0 "${convert[@]}" "${here[@]}" "$slower" -o "$tmp/slower.json"
expect 1 "$r8n" compare "$tmp/base.json" "$tmp/slower.json" --strict-env
expect 0 "${convert[@]}" "${here[@]}" --env cpu=Other "$slower" -o "$tmp/elsewhere.json"
expect 0 "$r8n" compare "$tmp/base.json" "$tmp/elsewhere.json"
grep -q 'RUNS ARE NOT COMPARABLE' "$tmp/out"
expect 2 "$r8n" compare "$tmp/base.json" "$tmp/elsewhere.json" --strict-env
echo "all good"
