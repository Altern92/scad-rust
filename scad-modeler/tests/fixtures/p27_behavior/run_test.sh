#!/usr/bin/env bash
# P27 (Fable calculation audit) on check_behavior: AC-13 imported STL is part of the render cache key,
# AC-14 the angle echo uses the worst |value| over every match (a mirrored copy echoes the same name)
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
B="check-behavior"
OPENSCAD=${OPENSCAD:-openscad}
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT; cd "$tmp"
fail=0
mk() { printf 'translate([0,0,%s]) cube([20,20,10]);\n' "$((10 + $1))" > servo.scad; "$OPENSCAD" --backend=Manifold -o servo.stl servo.scad >/dev/null 2>&1; }
cat > assembly.scad <<'S'
MODE = is_undef(MODE) ? "assembly" : MODE;
PART = is_undef(PART) ? "" : PART;
if (PART == "a") cube([20, 20, 10]);
if (PART == "b") import(convexity = 4, file = "servo.stl");   // P27b: named argument before file
S
echo '{"bodies": {"a": {"render": [{"MODE": "part", "PART": "a"}]}, "b": {"render": [{"MODE": "part", "PART": "b"}]}}, "joints": [{"a": "a", "b": "b", "max_gap": 0.3, "why": "sits on top"}]}' > behavior.json
mk 0; o=$("$SCAD_CHECK_BIN" "$B" --project-dir . 2>&1); r=$?
[ $r -eq 0 ] || { echo "AC-13 baseline: b on a should pass: $o" >&2; fail=1; }
mk 50; o=$("$SCAD_CHECK_BIN" "$B" --project-dir . 2>&1); r=$?
[ $r -eq 3 ] && grep -q "they do not touch" <<< "$o" || { echo "AC-13: moved imported STL, cache returned the old render: $o" >&2; fail=1; }
mk 0
cat > assembly.scad <<'S'
MODE = is_undef(MODE) ? "assembly" : MODE;
PART = is_undef(PART) ? "" : PART;
module side(tilt) { echo(UB_TILT = tilt); }
side(5);                      // right
mirror([1, 0, 0]) side(40);   // left copy swings 40 deg
if (PART == "a") cube([20, 20, 10]);
if (PART == "b") translate([0, 0, 10]) cube([20, 20, 10]);
S
echo '{"bodies":{"a":{"render":[{"MODE":"part","PART":"a"}]},"b":{"render":[{"MODE":"part","PART":"b"}]}},"joints":[{"a":"a","b":"b","max_gap":0.3,"why":"x","angle":{"echo":"UB_TILT","max_deg":15,"source":"datasheet"}}]}' > behavior.json
o=$("$SCAD_CHECK_BIN" "$B" --project-dir . 2>&1); r=$?
[ $r -eq 3 ] && grep -q "40" <<< "$o" || { echo "AC-14: second echo (40 deg) ignored (rc $r): $o" >&2; fail=1; }
exit $fail
