#!/usr/bin/env bash
# P12 / AC-7, AC-9, AC-10 (2026-11-01): declared through-holes match -> PASS;
# no declaration -> SKIP, never a guess; open mesh -> FAIL, never a silent PASS.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
OPENSCAD=${OPENSCAD:-openscad}
C="check-topology"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
die() { echo "$1" >&2; echo "$out" >&2; exit 1; }
plate='$fn=48; difference(){ cube([40,20,5]); for (x=[10,30]) translate([x,10,-1]) cylinder(d=5,h=7); }'
printf '// EXPECTED_THROUGH_HOLES: 2\n%s\n' "$plate" > "$tmp/ok.scad"
printf '%s\n' "$plate" > "$tmp/none.scad"
"$OPENSCAD" --backend=Manifold --render -o "$tmp/ok.stl" "$tmp/ok.scad" >/dev/null 2>&1

# AC-7
out=$("$SCAD_CHECK_BIN" "$C" --stl "$tmp/ok.stl" --scad "$tmp/ok.scad" 2>&1); rc=$?
[ "$rc" -eq 0 ] || die "AC-7: exit $rc, want 0"
grep -q <<< "$out" 'PASS' || die "AC-7: no PASS"

# AC-9
out=$("$SCAD_CHECK_BIN" "$C" --stl "$tmp/ok.stl" --scad "$tmp/none.scad" 2>&1); rc=$?
[ "$rc" -eq 0 ] || die "AC-9: exit $rc, want 0"
grep -q <<< "$out" 'SKIP' || die "AC-9: no SKIP"
grep -q <<< "$out" 'EXPECTED_THROUGH_HOLES' || die "AC-9: reason does not name the declaration"

# AC-10: a cube with its top face missing (10 of 12 triangles)
cp "$(dirname "$0")/open.stl" "$tmp/open.stl"
out=$("$SCAD_CHECK_BIN" "$C" --stl "$tmp/open.stl" --scad "$tmp/ok.scad" 2>&1); rc=$?
[ "$rc" -eq 3 ] || die "AC-10: exit $rc, want 3"
grep -q <<< "$out" 'not watertight' || die "AC-10: no 'not watertight'"
exit 0
