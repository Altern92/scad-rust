#!/usr/bin/env bash
# Proves "internal_gear_mesh" (not "gear_mesh") opts a same-sign pair out
# of the sign check -- a genuine internal/planetary mesh legitimately
# turns same-direction, and the check is deliberately scoped to
# joint_type == "gear_mesh" only.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
out=$("$SCAD_CHECK_BIN" motion-sweep --joints joints.json fake_a.stl fake_b.stl 2>&1)
actual=$?
if grep -q <<< "$out" "SAME-sign ratio\|ratio 0"; then
    echo "sign check incorrectly fired on an internal_gear_mesh-declared pair:" >&2
    echo "$out" >&2
    exit 1
fi
if ! grep -q <<< "$out" "cannot load fake_a.stl"; then
    echo "expected to fail past the sign check on the fake STL path, got:" >&2
    echo "$out" >&2
    exit 1
fi
exit 0
