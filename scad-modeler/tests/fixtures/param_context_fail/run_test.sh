#!/usr/bin/env bash
# Proves check_param_context catches the real axle_d incident shape:
# a shared parameter with 2 hardware-fit contexts where only one was
# ever actually verified.
set -uo pipefail

SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-$HOME/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
EXPECTED_EXIT=3
"$SCAD_CHECK_BIN" check-param-context --project-dir .
actual=$?
if [ "$actual" -eq "$EXPECTED_EXIT" ]; then
    exit 0
fi
echo "expected exit $EXPECTED_EXIT, got $actual" >&2
exit 1
