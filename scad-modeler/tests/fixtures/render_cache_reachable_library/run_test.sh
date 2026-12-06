#!/usr/bin/env bash
# Reachability-aware rendering cache regression for dynamic calls in OPENSCADPATH libraries.
set -uo pipefail
if ! command -v "${OPENSCAD:-openscad}" >/dev/null 2>&1; then
    [ "${SCAD_TEST_REQUIRE_TOOLS:-0}" = 1 ] && { echo "FAIL render_cache_reachable_library: openscad is missing" >&2; exit 1; }
    echo "SKIP render_cache_reachable_library: openscad is missing"; exit 0
fi
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
P="$t/project"; L="$t/libs/Fake"; mkdir -p "$P/parts" "$L"
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
run() { (cd "$P" && OPENSCADPATH="$t/libs" "$SCAD_CHECK_BIN" validate --all 2>&1); }
cat > "$L/random.scad" <<'SCAD'
module a() { b(); }
module b() { x = rands(0, 1, 1)[0]; cube(x); }
module label() { text("unused"); }
SCAD
cat > "$P/parts/plate.scad" <<'SCAD'
// EXPECTED_BBOX: [20, 10, 5]
// EXPECTED_THROUGH_HOLES: 0
use <Fake/random.scad>
cube([20, 10, 5]);
SCAD
run >/dev/null
out=$(run)
grep -q '^CACHED: build/plate.stl' <<< "$out" || die "unused dynamic library module was not cacheable"
printf '\n// content change\n' >> "$L/random.scad"
out=$(run)
grep -q '^CACHED: build/plate.stl' <<< "$out" && die "library content change was served from cache"
# Reach the random module through project-owned top-level code.
cat >> "$P/parts/plate.scad" <<'SCAD'
a();
SCAD
out=$(run)
grep -q '^CACHED: build/plate.stl' <<< "$out" && die "reachable rands() library module was cached"
echo "render_cache_reachable_library: unreachable dynamic calls cache; content edits and reachable rands miss"
