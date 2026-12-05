#!/usr/bin/env bash
# P63: the teeth shortcut checked symmetry to 0.1 mm, so a 0.06 mm bump on an R10 rotor passed as
# 4-fold symmetric and the 0..90 sweep never visited t=180, where the bump reaches a wall 0.04 mm
# off the rim. The shortcut must never turn a FAILing full sweep into a PASS -- with or without a
# clearance requirement -- and a huge tooth count must not make any shape "periodic".
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT; cd "$tmp"
fail=0
die() { echo "$1 (rc ${r:-?})" >&2; echo "${out:-}" | tail -6 >&2; exit 1; }
bad() { echo "$1 (rc $r)" >&2; echo "$out" | tail -6 >&2; fail=1; }
printf 'union() { cylinder(r=10, h=2, $fn=64); translate([-10.06, -0.5, 0]) cube([0.2, 1, 2]); }\n' > rotor.scad
printf 'cylinder(r=10, h=2, $fn=64);\n' > disc.scad
printf 'translate([10.04, -5, 0]) cube([2, 10, 2]);\n' > wall.scad
printf 'translate([-30, -1, 0]) cube([60, 2, 2]);\n' > bar.scad
printf 'translate([-5, 20, -1]) cube([10, 2, 4]);\n' > stop.scad
for f in rotor disc wall bar stop; do openscad -q --backend=Manifold -o $f.stl $f.scad >/dev/null 2>&1 || die "render $f failed"; done
j() { printf '{"static": ["%s"], "motion": [{"id": "spin", "range_deg": [0, 360], "step_deg": 2, "min_clearance_mm": %s, "drivers": [{"part": "%s", "type": "revolute", "axis": [0, 0, 1], "origin": [0, 0, 0], "ratio": 1%s}]}]}\n' "$1" "$2" "$3" "$4" > j.json; }
run() { out=$("$SCAD_CHECK_BIN" motion-sweep --joints j.json "$@" 2>&1); r=$?; }
j wall 0.03 rotor "";            run rotor.stl wall.stl; [ $r -eq 3 ] || bad "baseline: full sweep must FAIL (bump hits the wall)"
j wall 0.03 rotor ', "teeth": 4'; run rotor.stl wall.stl; [ $r -eq 3 ] || bad "teeth shortcut did not FAIL where the full sweep FAILs"
grep -q "gear periodicity: sweeping" <<< "$out" && bad "shortcut taken despite min_clearance_mm > 0"
# bug 1: no clearance requirement -- the full sweep FAILs, so the shortcut must too
j wall 0 rotor "";               run rotor.stl wall.stl; [ $r -eq 3 ] || bad "baseline: full sweep at clearance 0 must FAIL"
j wall 0 rotor ', "teeth": 4';    run rotor.stl wall.stl; [ $r -eq 3 ] || bad "teeth=4 shortcut PASSed a 0.06 mm bump the full sweep FAILs"
grep -q "gear periodicity: sweeping" <<< "$out" && bad "shortcut taken on a rotor that is not 4-fold symmetric"
# a truly 4-fold symmetric disc keeps the shortcut and PASSes (0.04 mm rim gap everywhere)
j wall 0 disc ', "teeth": 4';     run disc.stl wall.stl; [ $r -eq 0 ] || bad "symmetric disc must PASS"
grep -q "gear periodicity: sweeping" <<< "$out" || bad "shortcut lost on a truly symmetric disc"
# bug 2: a bar with "teeth": 2000 turns 0.18 deg per pitch (tip moves < 0.1 mm) -- not periodic
j stop 0 bar "";                 run bar.stl stop.stl; [ $r -eq 3 ] || bad "baseline: bar must hit the stop"
j stop 0 bar ', "teeth": 2000';   run bar.stl stop.stl; [ $r -eq 3 ] || bad "teeth=2000 made a plain bar look periodic"
grep -q "gear periodicity: sweeping" <<< "$out" && bad "shortcut taken on a bar with teeth 2000"
[ $fail -eq 0 ] && echo "motion_period_shortcut_clearance: OK"
exit $fail
