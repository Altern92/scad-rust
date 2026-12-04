#!/usr/bin/env bash
# check-fea with the real Gmsh CLI: a steel cantilever under 1 N passes; the same case with a
# yield strength of 0.001 MPa must FAIL (exit 3), proving the gate can fail.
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
[ $rc -eq 0 ] || die "(a) cantilever under 1 N: expected PASS, rc=$rc"
sed 's/"yield_mpa": 250/"yield_mpa": 0.001/' "$here/fea.json" > "$t/fea.json"
out=$("$SCAD_CHECK_BIN" check-fea --project-dir "$t" 2>&1); rc=$?
[ $rc -eq 3 ] || die "(b) yield 0.001 MPa: expected FAIL exit 3, rc=$rc"
out=$(GMSH=/nonexistent/gmsh "$SCAD_CHECK_BIN" check-fea --project-dir "$t" 2>&1); rc=$?
[ $rc -eq 2 ] && grep -q "NOT CHECKED" <<< "$out" || die "(c) Gmsh missing: expected not checked exit 2, rc=$rc"
echo "fea_real: PASS, FAIL and missing-Gmsh cases behave"
