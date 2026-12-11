#!/usr/bin/env bash
# End-to-end render-cache regression against the shipped BOSL2 gear project.
set -uo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SOURCE="$(cd "$HERE/../../../examples/gear_reduction" && pwd)"
SCAD_CHECK_BIN="${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-$HERE/../../../rust/target}/release/scad-check}"
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
skip() {
    if [ "${SCAD_TEST_REQUIRE_TOOLS:-0}" = 1 ]; then die "$1"; fi
    echo "SKIP render_cache_bosl2: $1"
    exit 0
}
command -v "${OPENSCAD:-openscad}" >/dev/null 2>&1 || skip "OpenSCAD is missing"
version=$("${OPENSCAD:-openscad}" --version 2>&1 || true)
grep -q 'OpenSCAD version' <<< "$version" || skip "OpenSCAD version banner is unavailable"

t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
probe="$t/probe"
cp -R "$SOURCE" "$probe"
if ! (cd "$probe" && "$SCAD_CHECK_BIN" env-gate --project-dir "$probe" >/dev/null 2>&1); then
    skip "BOSL2 is unavailable to OpenSCAD"
fi

TIMEFORMAT='%3R'
timed_validate() {
    local project="$1" result_json="$2" output="$3" timing="$4"
    { time (cd "$project" && SCAD_DEBUG_RENDER_CACHE=1 "$SCAD_CHECK_BIN" validate --all --result-json "$result_json" >"$output" 2>&1); } 2>"$timing"
    local rc=$?
    [ "$rc" -eq 0 ] || { out=$(cat "$output"); die "validate --all failed in $project"; }
    cat "$timing"
}
untimed_validate() {
    local project="$1" result_json="$2" output="$3"
    (cd "$project" && SCAD_NO_CACHE=1 "$SCAD_CHECK_BIN" validate --all --result-json "$result_json" >"$output" 2>&1)
}
cache_count() {
    local line
    line=$(grep -E '^render: [0-9]+ of [0-9]+ renders reused' "$1" | tail -1)
    [ -n "$line" ] || return 1
    sed -E 's/^render: ([0-9]+) of ([0-9]+) renders reused.*/\1 \2/' <<< "$line"
}

# One round keeps CI time down; the PR body has the three-run timings.
for sample in 1; do
    project="$t/sample-$sample"
    cp -R "$SOURCE" "$project"
    untimed_validate "$project" "$t/no-cache-$sample.json" "$t/no-cache-$sample.out" || { out=$(cat "$t/no-cache-$sample.out"); die "SCAD_NO_CACHE baseline failed"; }
    grep -Eq '^render: 0 of [0-9]+ renders reused' "$t/no-cache-$sample.out" || { out=$(cat "$t/no-cache-$sample.out"); die "SCAD_NO_CACHE reused a render"; }
    cold=$(timed_validate "$project" "$t/cold-$sample.json" "$t/cold-$sample.out" "$t/cold-$sample.time")
    grep -Eq '^render: 0 of [0-9]+ renders reused' "$t/cold-$sample.out" || { out=$(cat "$t/cold-$sample.out"); die "fresh render cache was unexpectedly warm"; }
    warm=$(timed_validate "$project" "$t/warm-$sample.json" "$t/warm-$sample.out" "$t/warm-$sample.time")
    counts=$(cache_count "$t/warm-$sample.out") || { out=$(cat "$t/warm-$sample.out"); die "warm run has no render-cache summary"; }
    reused=${counts%% *}
    total=${counts##* }
    [ "$reused" -gt 0 ] || {
        out=$(grep '^RENDER_CACHE_WHY ' "$t/warm-$sample.out" | sort -u)
        out+=$'\n--- key input diff (cold vs warm) ---\n'
        out+=$(diff -u <(grep '^RENDER_CACHE_INPUT ' "$t/cold-$sample.out" | sort) <(grep '^RENDER_CACHE_INPUT ' "$t/warm-$sample.out" | sort) || true)
        out+=$'\n--- warm output ---\n'; out+=$(cat "$t/warm-$sample.out")
        die "warm run reused no renders; uncacheable sources and differing key inputs are listed above"
    }
    grep -q 'CACHED: build/pinion.stl' "$t/warm-$sample.out" || { out=$(cat "$t/warm-$sample.out"); die "pinion render was not reused"; }
    grep -q 'CACHED: build/spur.stl' "$t/warm-$sample.out" || { out=$(cat "$t/warm-$sample.out"); die "spur render was not reused"; }
    diff -u <(jq -S '.records' "$t/no-cache-$sample.json") <(jq -S '.records' "$t/warm-$sample.json") || die "warm records differ from SCAD_NO_CACHE records"
    echo "sample $sample cold=${cold}s warm=${warm}s reused=$reused/$total"
done

# A direct dynamic primitive in one part must make that part miss while the other can still hit.
negative="$t/negative"
cp -R "$SOURCE" "$negative"
(cd "$negative" && "$SCAD_CHECK_BIN" validate --all >/dev/null 2>&1) || die "negative baseline failed"
printf '\necho(rands(0,1,1)[0]);\n' >> "$negative/parts/pinion.scad"
out=$(cd "$negative" && "$SCAD_CHECK_BIN" validate --all 2>&1) || die "negative validation failed"
grep -q 'CACHED: build/spur.stl' <<< "$out" || die "unchanged spur render did not hit cache"
grep -q 'CACHED: build/pinion.stl' <<< "$out" && die "part with direct rands() was reused"
echo "render_cache_bosl2: cold/warm run, records match, SCAD_NO_CACHE misses, direct rands() misses"
