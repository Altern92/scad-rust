#!/usr/bin/env bash
# Proves the fixed version of the same incident passes cleanly -- a
# regression suite that only ever tests the FAIL case can't distinguish
# "check works" from "check always fails."
set -uo pipefail
EXPECTED_EXIT=0
"$SCAD_CHECK_BIN" check-margin-provenance --scad params.scad --parts-dir parts
actual=$?
if [ "$actual" -eq "$EXPECTED_EXIT" ]; then
    exit 0
fi
echo "expected exit $EXPECTED_EXIT, got $actual" >&2
exit 1
