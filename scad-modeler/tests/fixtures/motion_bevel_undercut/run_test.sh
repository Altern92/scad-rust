#!/usr/bin/env bash
# P79: a bevel gear whose virtual tooth count z/cos(gamma) is below the undercut limit 2/sin^2(alpha)
# gets a WARNING (exit unchanged: WARN is a note, not a verdict). 12T:12T miter at 90 deg, alpha 20 deg:
# z_v = 12/cos 45 = 16.97 < 17.10 -> WARN on both gears. Control: 13T:13T, z_v = 18.38 -> no WARN.
# Gears are stand-in discs (24-fold symmetric, so the axes are measured) on axes meeting at the origin.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT; cd "$tmp"
fail=0
die() { echo "$1" >&2; exit 1; }
bad() { echo "$1 (rc $r)" >&2; echo "$out" | tail -8 >&2; fail=1; }
printf 'translate([0, 0, 10]) cylinder(r=5, h=3, $fn=24);\n' > ga.scad
printf 'translate([10, 0, 0]) rotate([0, 90, 0]) cylinder(r=5, h=3, $fn=24);\n' > gb.scad
for f in ga gb; do openscad -q --backend=Manifold -o $f.stl $f.scad >/dev/null 2>&1 || die "render $f failed"; done
j() { printf '{"contacts": [{"pair": ["ga", "gb"], "joint_type": "gear_mesh", "kind": "bevel", "shaft_angle": 90, "pressure_angle": 20, "multi_region_ok": true, "expected_interference_mm": [0, 0.05], "derivation": "test fixture"}], "motion": [{"id": "bevel", "range_deg": [0, 30], "step_deg": 10, "min_clearance_mm": 0, "drivers": [{"part": "ga", "type": "revolute", "axis": [0, 0, 1], "origin": [0, 0, 0], "ratio": 1, "teeth": %s}, {"part": "gb", "type": "revolute", "axis": [1, 0, 0], "origin": [0, 0, 0], "ratio": -1, "teeth": %s}]}]}\n' "$1" "$2" > j.json; }
run() { out=$("$SCAD_CHECK_BIN" motion-sweep --joints j.json ga.stl gb.stl 2>&1); r=$?; }
j 12 12; run
[ $r -eq 0 ] || bad "12T miter: WARN must not change the exit code"
grep -q "OK: bevel axes ga<->gb intersect" <<< "$out" || bad "12T miter: bevel axis check did not run"
[ "$(grep -c 'WARNING: bevel gear_mesh ga<->gb: bevel gear .g[ab]. (12T) has 17.0 virtual teeth .*needs >= 17.1' <<< "$out")" -eq 2 ] || bad "12T miter: expected an undercut WARNING naming each gear"
j 13 13; run
[ $r -eq 0 ] || bad "13T miter control: expected exit 0"
grep -q "OK: bevel axes ga<->gb intersect" <<< "$out" || bad "13T control: bevel axis check did not run"
grep -q "virtual teeth" <<< "$out" && bad "13T miter control (z_v 18.4 >= 17.1) must not WARN"
[ $fail -eq 0 ] && echo "motion_bevel_undercut: OK"
exit $fail
