#!/usr/bin/env bash
# P26 / AC-8, AC-9 (Fable audit e9). Every section piece within `reach` was unioned into one beam, so an
# unloaded sibling prong 25 mm away "carried" the load (356 -> 5 MPa), and stations ran 5-95 %, so a bar
# stopping 4.5 mm short of both ends passed. A bare-list fasteners.json crashed the gate (AttributeError).
set -uo pipefail

SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-$HOME/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT; mkdir -p "$tmp/build/positioned"
OPENSCAD=${OPENSCAD:-openscad}
printf 'translate([0,-1,-1]) cube([30,2,2]);\n' > "$tmp/rod.scad"
printf 'union() { translate([0,-1,-1]) cube([30,2,2]); translate([0,-1,24]) cube([30,2,2]); translate([-3,-1,-1]) cube([3.5,2,27]); }\n' > "$tmp/fork.scad"
printf 'translate([4.5,-1,-1]) cube([91,2,2]);\n' > "$tmp/short.scad"
for name in rod fork short; do "$OPENSCAD" -o "$tmp/build/positioned/$name.stl" "$tmp/$name.scad" >/dev/null 2>&1 || exit 1; done
cd "$tmp"; fail=0
cp build/positioned/rod.stl build/positioned/rod_l.stl   # AC-3b: a mirror copy must not make "rod" ambiguous
case_() { printf '{"name":"%s","part":"%s","support":[0,0,0],"at":[%s,0,0],"force_N":[0,0,-%s],"material":"PETG Basic"}' "$1" "$2" "$3" "$4"; }
echo "{\"cases\":[$(case_ rod rod 30 5),$(case_ fork fork 30 5),$(case_ short short 100 0.01)]}" > loads.json
o=$("$SCAD_CHECK_BIN" check-strength --project-dir . 2>&1); r=$?
grep -q <<< "$o" "matches 2" && { echo "AC-3b: part name rod matched its copy rod_l: $o" >&2; fail=1; }
grep -q <<< "$o" "FAIL load rod" || { echo "baseline: lone 2x2 rod should fail: $o" >&2; fail=1; }
grep -q <<< "$o" "FAIL load fork" || { echo "AC-8: sibling prong carried the load: $(grep fork <<< "$o")" >&2; fail=1; }
grep -A1 "FAIL load short" <<< "$o" | grep -q "no material" || { echo "AC-8: bar short of both ends passed: $(grep -A1 short <<< "$o")" >&2; fail=1; }
rm loads.json; echo '[{"name":"s","start":[0,0,0],"axis":[0,0,-1],"d":3,"length":5}]' > fasteners.json
o=$("$SCAD_CHECK_BIN" check-strength --project-dir . 2>&1); r=$?
! grep -q <<< "$o" "Traceback" && [ $r -eq 2 ] || { echo "AC-9: bare-list fasteners.json (rc $r): $o" >&2; fail=1; }
exit $fail
