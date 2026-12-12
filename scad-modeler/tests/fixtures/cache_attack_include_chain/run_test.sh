#!/usr/bin/env bash
# H3 attack 1: a file four levels deep in an include<>/use<> chain changes the part's width. The warm
# run must have used the cache (else this test proves nothing), and the edit must not be served from it:
# the fresh verdict is FAIL, the stale cached render would give PASS. The deepest include follows code
# on the same line, which the old line-start-only dependency scan did not see.
set -uo pipefail
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
P="$t/p"; mkdir -p "$P/parts" "$P/lib/sub/deep"
printf '// EXPECTED_BBOX: [20, 10, 5]\n// EXPECTED_THROUGH_HOLES: 0\ninclude <../lib/a.scad>\ncube([w(), 10, 5]);\n' > "$P/parts/plate.scad"
printf 'include <sub/b.scad>\n' > "$P/lib/a.scad"
printf 'use <c.scad>\nfunction w() = c_w();\n' > "$P/lib/sub/b.scad"
printf 'function c_w() = d_w(); include <deep/d.scad>\n' > "$P/lib/sub/c.scad"
printf 'function d_w() = 20;\n' > "$P/lib/sub/deep/d.scad"
run() { (cd "$P" && "$SCAD_CHECK_BIN" validate --all 2>&1); }
run >/dev/null
out=$(run)
grep -q 'dimensions=PASS' <<< "$out" || die "baseline dimensions not PASS"
grep -q '^CACHED: build/plate.stl' <<< "$out" || die "warm run did not reuse the render cache"
printf 'function d_w() = 30;\n' > "$P/lib/sub/deep/d.scad"
out=$(run)
grep -q '^CACHED: build/plate.stl' <<< "$out" && die "edit four includes deep was served from the render cache"
grep -q 'dimensions=FAIL' <<< "$out" || die "edit four includes deep did not give the fresh FAIL"
warm="$out"
rm -rf "$P/build"
cold=$(run)
grep '^CHECK_RESULT ' <<< "$warm" > "$t/warm.verdicts"
grep '^CHECK_RESULT ' <<< "$cold" > "$t/cold.verdicts"
cmp -s "$t/warm.verdicts" "$t/cold.verdicts" || die "changed-project warm verdicts differ from cold"
echo "cache_attack_include_chain: deep include/use edit is a cache miss and FAILs"
