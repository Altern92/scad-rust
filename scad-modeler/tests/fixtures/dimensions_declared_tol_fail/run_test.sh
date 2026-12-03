#!/usr/bin/env bash
# Proves `// EXPECTED_BBOX_TOL:` tightens check-dimensions: the same 0.2 mm
# slip passes under the derived bound (control) and fails with the declaration.
# Also proves a declaration can never LOOSEN the gate.
set -uo pipefail
OPENSCAD=${OPENSCAD:-openscad}
CHK="$SCAD_CHECK_BIN"
"$OPENSCAD" --backend=Manifold --render -o part.stl part.scad >/dev/null 2>&1
fail() { echo "$1" >&2; echo "$2" >&2; rm -f part.stl loose.scad nodecl.scad; exit 1; }

out=$("$CHK" check-dimensions --stl part.stl --scad part.scad 2>&1); rc=$?
[ "$rc" -eq 3 ] || fail "declared tol: expected exit 3, got $rc" "$out"

grep -v EXPECTED_BBOX_TOL part.scad > nodecl.scad
out=$("$CHK" check-dimensions --stl part.stl --scad nodecl.scad 2>&1); rc=$?
[ "$rc" -eq 0 ] || fail "control (derived bound only): expected exit 0, got $rc" "$out"

sed 's#EXPECTED_BBOX_TOL: 0.01#EXPECTED_BBOX_TOL: 5#' part.scad > loose.scad
out=$("$CHK" check-dimensions --stl part.stl --scad loose.scad 2>&1); rc=$?
[ "$rc" -eq 0 ] || fail "loose declaration: expected the derived bound (exit 0), got $rc" "$out"
grep -q <<< "$out" "looser than the derived bound" || fail "loose declaration: NOTE missing" "$out"
printf '%s\n' "$out" | sed -n 's/.*within \[\([^]]*\)\].*/\1/p' | tr ',' '\n' | \
    awk 'NF { if ($1 >= 1.0) bad=1; found=1 } END { exit !(found && !bad) }' || \
    fail "loose declaration widened the tolerance" "$out"
rm -f part.stl loose.scad nodecl.scad
exit 0
