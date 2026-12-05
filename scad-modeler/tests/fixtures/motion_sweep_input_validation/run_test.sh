#!/usr/bin/env bash
# motion-sweep bad input must be a usage error (rc 4), never a silent PASS:
# - a step_deg/range_deg pair needing more than 1e6 positions used to wrap the usize step count
#   (1e-300 -> ~23 samples -> PASS past a pin the bar hits);
# - a numeric field given as a string/null/bool used to fall back to its default ("0.5" -> 0).
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT; cd "$tmp"
fail=0
bad() { echo "$1 (rc $r)" >&2; echo "$out" | tail -8 >&2; fail=1; }
run() { out=$(perl -e "alarm 60; exec @ARGV" "$SCAD_CHECK_BIN" motion-sweep "$@" 2>&1); r=$?; }
printf 'translate([-30, -1, 0]) cube([60, 2, 2]);\n' > bar.scad
printf 'rotate([0, 0, 45]) translate([24, -0.5, -1]) cube([1, 1, 4]);\n' > pin.scad
printf 'cylinder(r=10, h=2, $fn=64);\n' > rotor.scad
printf 'translate([10.04, -5, 0]) cube([2, 10, 2]);\n' > wall.scad
for f in bar pin rotor wall; do openscad -q --backend=Manifold -o $f.stl $f.scad >/dev/null 2>&1 || { echo "render $f failed" >&2; exit 1; }; done
s() { printf '{"static": ["pin"], "motion": [{"id": "spin", "range_deg": %s, "step_deg": %s, "drivers": [{"part": "bar", "type": "revolute", "axis": [0, 0, 1], "origin": [0, 0, 0], "ratio": 1}]}]}\n' "$1" "$2" > s.json; }
s '[0, 360]' 2;      run --joints s.json bar.stl pin.stl; [ $r -eq 3 ] || bad "baseline: bar must hit the pin"
s '[0, 360]' 1e-300; run --joints s.json bar.stl pin.stl; [ $r -eq 4 ] && grep -q "sweep positions" <<< "$out" || bad "step_deg 1e-300 not a usage error"
s '[0, 360]' 1e-15;  run --joints s.json bar.stl pin.stl; [ $r -eq 4 ] || bad "step_deg 1e-15 not a usage error (hang?)"
s '[0, 1e300]' 2;    run --joints s.json bar.stl pin.stl; [ $r -eq 4 ] || bad "range_deg 1e300 not a usage error"
s '[0, 360]' 2;      run --joints s.json --step-deg 1e-300 bar.stl pin.stl; [ $r -eq 4 ] || bad "--step-deg 1e-300 not a usage error"
c() { printf '{"static": ["wall"], "motion": [{"id": "spin", "range_deg": %s, "step_deg": 2, "min_clearance_mm": %s, "drivers": [{"part": "rotor", "type": "revolute", "axis": %s, "origin": [0, 0, 0], "ratio": %s%s}]}]}\n' "$1" "$2" "$3" "$4" "$5" > c.json; }
c '[0, 90]' 0.5 '[0, 0, 1]' 1 "";  run --joints c.json rotor.stl wall.stl; [ $r -eq 3 ] || bad "baseline: numeric 0.5 mm clearance must FAIL"
for args in "min_clearance_mm|[0, 90]|\"0.5\"|[0, 0, 1]|1|" \
            "min_clearance_mm|[0, 90]|null|[0, 0, 1]|1|" \
            "ratio|[0, 90]|0|[0, 0, 1]|\"1\"|" \
            "teeth|[0, 90]|0|[0, 0, 1]|1|, \"teeth\": true" \
            "range_deg|[0, \"90\"]|0|[0, 0, 1]|1|" \
            "axis|[0, 90]|0|[0, \"0\", 1]|1|"; do
    IFS='|' read -r field range mc axis ratio extra <<< "$args"
    c "$range" "$mc" "$axis" "$ratio" "$extra"; run --joints c.json rotor.stl wall.stl
    [ $r -eq 4 ] && grep -q "\"$field\"" <<< "$out" || bad "wrong-type $field not a usage error naming the field"
done
[ $fail -eq 0 ] && echo "motion_sweep_input_validation: OK"
exit $fail
