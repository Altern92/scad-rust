#!/usr/bin/env bash
# P63: the teeth shortcut checks symmetry to 0.1 mm, so a 0.06 mm bump on an R10 rotor passes as
# 4-fold symmetric. With a positive clearance requirement the full range must be swept: the bump
# reaches a wall 0.04 mm off the rim at t=180, which the 0..90 shortcut never visits.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT; cd "$tmp"
die() { echo "$1" >&2; echo "${out:-}" | tail -20 >&2; exit 1; }
printf 'union() { cylinder(r=10, h=2, $fn=64); translate([-10.06, -0.5, 0]) cube([0.2, 1, 2]); }\n' > rotor.scad
printf 'translate([10.04, -5, 0]) cube([2, 10, 2]);\n' > wall.scad
for f in rotor wall; do openscad -q --backend=Manifold -o $f.stl $f.scad >/dev/null 2>&1 || die "render $f failed"; done
j() { printf '{"static": ["wall"], "motion": [{"id": "spin", "range_deg": [0, 360], "step_deg": 2, "min_clearance_mm": %s, "drivers": [{"part": "rotor", "type": "revolute", "axis": [0, 0, 1], "origin": [0, 0, 0], "ratio": 1%s}]}]}\n' "$1" "$2" > j.json; }
run() { out=$("$SCAD_CHECK_BIN" motion-sweep --joints j.json rotor.stl wall.stl 2>&1); r=$?; }
j 0.03 "";            run; [ $r -ne 0 ] || die "baseline: full sweep must FAIL (bump hits the wall)"
j 0.03 ', "teeth": 4'; run; [ $r -ne 0 ] || die "teeth shortcut PASSed where the full sweep FAILs"
grep -q "gear periodicity: sweeping" <<< "$out" && die "shortcut taken despite min_clearance_mm > 0"
j 0 ', "teeth": 4';    run; grep -q "gear periodicity: sweeping" <<< "$out" || die "shortcut lost when no clearance is required"
echo "motion_period_shortcut_clearance: OK"
