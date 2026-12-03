#!/usr/bin/env bash
# Proves motion_sweep's gear-ratio sign check (added 2026-09-04) refuses
# to sweep a declared gear_mesh pair whose drivers share the same sign --
# same shape as the real pinion/spur pair (see the real gear_reduction
# example), but with the spur's ratio wrongly left positive. Uses fake STL
# paths deliberately: the sign check must fail BEFORE any mesh is loaded.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
EXPECTED_EXIT=3
out=$("$SCAD_CHECK_BIN" motion-sweep --joints joints.json fake_a.stl fake_b.stl 2>&1)
actual=$?
if [ "$actual" -ne "$EXPECTED_EXIT" ]; then
    echo "expected exit $EXPECTED_EXIT, got $actual" >&2
    echo "$out" >&2
    exit 1
fi
if ! grep -q <<< "$out" "SAME-sign ratio"; then
    echo "expected 'SAME-sign ratio' in output, got:" >&2
    echo "$out" >&2
    exit 1
fi
exit 0
