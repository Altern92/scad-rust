#!/usr/bin/env bash
# 2026-11-01: a motion entry written as {"part", "axis", "pivot"} (no "drivers") crashed
# motion_sweep with KeyError: 'drivers'. mechanics was FAIL, but the only explanation was
# a traceback, so agents read the script's source to learn the format. The failure must name
# the missing field and show the expected shape, without a traceback.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
M=motion-sweep
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
printf 'cube(5);' > a.scad; openscad -o a.stl a.scad >/dev/null 2>&1
cp a.stl b.stl
echo '{"contacts": [], "motion": [{"part": "b", "axis": [1,0,0], "pivot": [0,0,5], "range_deg": [0, 90]}]}' > joints.json
out=$("$SCAD_CHECK_BIN" "$M" --joints joints.json a.stl b.stl 2>&1); rc=$?
[ "$rc" -eq 3 ] || { echo "malformed motion entry expected FAIL exit 3, got $rc" >&2; echo "$out" >&2; exit 1; }
grep -q <<< "$out" Traceback && { echo "malformed motion entry still crashes:" >&2; echo "$out" | tail -3 >&2; exit 1; }
grep -q <<< "$out" '"drivers"' || { echo "message does not name the missing \"drivers\" field" >&2; echo "$out" >&2; exit 1; }
exit 0
