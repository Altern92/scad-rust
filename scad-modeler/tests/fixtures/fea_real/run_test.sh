#!/usr/bin/env bash
# check-fea with real Gmsh: the declared 20/10/5 mm sizes do not ensure refinement, and a
# finer series either converges or is reported INCONCLUSIVE, depending on the Gmsh build (see (b)).
set -uo pipefail
if ! command -v "${GMSH:-gmsh}" >/dev/null 2>&1; then
    [ "${SCAD_TEST_REQUIRE_TOOLS:-0}" = 1 ] && { echo "FAIL fea_real: gmsh is missing" >&2; exit 1; }
    echo "SKIP fea_real: gmsh is missing"; exit 0
fi
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
cp "$here/cantilever.stl" "$here/fea.json" "$t/"
out=$("$SCAD_CHECK_BIN" check-fea --project-dir "$t" 2>&1); rc=$?
[ $rc -eq 5 ] && grep -q "mesh levels do not refine enough (r21=" <<< "$out" || die "(a) cantilever 20/10/5: expected INCONCLUSIVE mesh-ratio reason, rc=$rc"
sed 's/"h_mm": \[20, 10, 5\]/"h_mm": [10, 5, 2.5]/' "$here/fea.json" > "$t/fea.json"
out=$("$SCAD_CHECK_BIN" check-fea --project-dir "$t" 2>&1); rc=$?
# (b) a refining series: ~0.5 % changes sit at Gmsh's mesh noise, so Linux CI converges (0) and macOS may not (5)
{ [ $rc -eq 0 ] && grep -q "OK   fea cantilever: 3 levels" <<< "$out"; } || { [ $rc -eq 5 ] && grep -Eq "Richardson mesh sequence is (oscillatory|divergent)|Richardson mesh convergence unavailable" <<< "$out"; } || die "(b) cantilever 10/5/2.5: expected PASS with 3 levels or INCONCLUSIVE with a Richardson reason, rc=$rc"
sed 's/"safety": 1,/"safety": 1000000000,/' "$here/fea.json" > "$t/fea.json"
out=$("$SCAD_CHECK_BIN" check-fea --project-dir "$t" 2>&1); rc=$?
[ $rc -eq 3 ] || die "(c) safety 1e9 on PETG Basic: expected FAIL exit 3, rc=$rc"
# (e) AC-R29.2: a bare yield_mpa has no source, so the same FAIL must not be given (INCONCLUSIVE 5)
sed -e 's/"material": "PETG Basic",/"yield_mpa": 36,/' -e 's/"safety": 1,/"safety": 1000000000,/' "$here/fea.json" > "$t/fea.json"
out=$("$SCAD_CHECK_BIN" check-fea --project-dir "$t" 2>&1); rc=$?
[ $rc -eq 5 ] || die "(e) yield_mpa without a source: expected INCONCLUSIVE exit 5, rc=$rc"
sed 's/"safety": 1,/"safety": 1000000000,/' "$here/fea.json" > "$t/fea.json"
out=$(GMSH=/nonexistent/gmsh "$SCAD_CHECK_BIN" check-fea --project-dir "$t" 2>&1); rc=$?
[ $rc -eq 2 ] && grep -q "NOT CHECKED" <<< "$out" || die "(d) Gmsh missing: expected not checked exit 2, rc=$rc"
echo "fea_real: PASS, FAIL and missing-Gmsh cases behave"
