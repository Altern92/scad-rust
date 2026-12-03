#!/usr/bin/env bash
# Proves check_margin_provenance catches the real jackshaft_bearing_
# wall_at_diff incident shape: an assert whose formula omits clearance
# terms the geometry applies to the assert's own dependencies.
set -uo pipefail

SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-$HOME/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
EXPECTED_EXIT=3
"$SCAD_CHECK_BIN" check-margin-provenance --scad params.scad --parts-dir parts
actual=$?
if [ "$actual" -eq "$EXPECTED_EXIT" ]; then
    exit 0
fi
echo "expected exit $EXPECTED_EXIT, got $actual" >&2
exit 1
