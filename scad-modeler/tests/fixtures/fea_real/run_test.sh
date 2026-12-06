#!/usr/bin/env bash
# check-fea with real Gmsh: the declared 20/10/5 mm sizes do not ensure refinement, and a
# finer series still exposes the nonconvergent peak stress at the fixed-face singularity.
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
[ $rc -eq 5 ] && grep -Eq "Richardson mesh sequence is (oscillatory|divergent)|Richardson mesh convergence unavailable" <<< "$out" || die "(b) cantilever 10/5/2.5: expected INCONCLUSIVE nonconvergent stress, rc=$rc"
sed 's/"yield_mpa": 250/"yield_mpa": 0.001/' "$here/fea.json" > "$t/fea.json"
out=$("$SCAD_CHECK_BIN" check-fea --project-dir "$t" 2>&1); rc=$?
[ $rc -eq 3 ] || die "(c) yield 0.001 MPa: expected FAIL exit 3, rc=$rc"
out=$(GMSH=/nonexistent/gmsh "$SCAD_CHECK_BIN" check-fea --project-dir "$t" 2>&1); rc=$?
[ $rc -eq 2 ] && grep -q "NOT CHECKED" <<< "$out" || die "(d) Gmsh missing: expected not checked exit 2, rc=$rc"
echo "fea_real: PASS, FAIL and missing-Gmsh cases behave"
