#!/bin/sh
# R7: measure cold and warm validate runs and ensure caching does not change verdicts.
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo=$(CDPATH= cd -- "$here/../.." && pwd)
target=${CARGO_TARGET_DIR:-"$repo/scad-modeler/rust/target"}
bin=${SCAD_CHECK_BIN:-"$target/release/scad-check"}
tmp=$(mktemp -d "${TMPDIR:-/tmp}/scad-r7.XXXXXX")
trap 'rm -rf "$tmp"' 0 HUP INT TERM
project="$tmp/project"
mkdir -p "$project"
cp -R "$repo/scad-modeler/examples/gear_reduction/." "$project/"
rm -rf "$project/build"

die() { echo "R7 cache check: $*" >&2; exit 1; }
json="$tmp/result.json"
stdout="$tmp/stdout"
run_validate() {
    (cd "$project" && "$bin" validate --all --result-json "$json") >"$stdout" 2>&1 || {
        cat "$stdout" >&2
        die "validate --all failed"
    }
    cp "$json" "$1"
    cp "$stdout" "$2"
}

run_validate "$tmp/cold.json" "$tmp/cold.out"
run_validate "$tmp/warm.json" "$tmp/warm.out"

jq -e '.timings.total_s and (.timings.gates | type == "object")' "$tmp/cold.json" >/dev/null || die "cold result is missing timings"
jq -e '.timings.total_s and (.timings.gates | type == "object")' "$tmp/warm.json" >/dev/null || die "warm result is missing timings"
cold_s=$(jq -r '.timings.total_s' "$tmp/cold.json")
warm_s=$(jq -r '.timings.total_s' "$tmp/warm.json")
ratio=$(perl -e 'printf "%.6f", $ARGV[1]/$ARGV[0]' "$cold_s" "$warm_s")
printf 'cold_s=%s\nwarm_s=%s\nratio=%s\n' "$cold_s" "$warm_s" "$ratio"
printf '\nPer-check timings (cold_s / warm_s / warm_cache_hit):\n'
jq -rn --slurpfile c "$tmp/cold.json" --slurpfile w "$tmp/warm.json" '($c[0].timings.gates|keys)+($w[0].timings.gates|keys) | unique[] as $k | "\($k) \($c[0].timings.gates[$k].wall_s // 0) / \($w[0].timings.gates[$k].wall_s // 0) / \($w[0].timings.gates[$k].reused // false)"'

jq -S '[.records[] | {check: .check, id: .id, verdict: .verdict}] | sort_by(.check,.id,.verdict)' "$tmp/cold.json" >"$tmp/cold.verdicts"
jq -S '[.records[] | {check: .check, id: .id, verdict: .verdict}] | sort_by(.check,.id,.verdict)' "$tmp/warm.json" >"$tmp/warm.verdicts"
cmp -s "$tmp/cold.verdicts" "$tmp/warm.verdicts" || die "warm (check, record id, verdict) set differs from cold"
jq -e '[.timings.gates[]?.reused] | all(not)' "$tmp/cold.json" >/dev/null || die "cold run unexpectedly reported a cache hit"
expected_hits='["assembly_sequence","collisions","contact_geometry","mechanics","step"]'
actual_hits=$(jq -c '[.timings.gates | to_entries[] | select(.value.reused) | .key] | sort' "$tmp/warm.json")
[ "$actual_hits" = "$expected_hits" ] || die "warm cache-hit checks were $actual_hits, expected $expected_hits"

# The gate timing flag is the cache-hit signal: check that it agrees across the two
# JSON reports for each gate, rather than silently accepting a missing warm field.
jq -e 'all(.timings.gates[]; has("reused") and (.reused|type=="boolean"))' "$tmp/cold.json" >/dev/null || die "cold gate timing lacks cache-hit field"
jq -e 'all(.timings.gates[]; has("reused") and (.reused|type=="boolean"))' "$tmp/warm.json" >/dev/null || die "warm gate timing lacks cache-hit field"
if perl -e 'exit(($ARGV[0] > 0.40) ? 0 : 1)' "$ratio"; then
    die "warm/cold ratio $ratio exceeds 0.40"
fi
