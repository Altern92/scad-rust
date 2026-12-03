#!/usr/bin/env bash
set -uo pipefail
EXPECTED_EXIT=0
"$SCAD_CHECK_BIN" check-margin-provenance --scad params.scad --parts-dir parts
actual=$?
if [ "$actual" -eq "$EXPECTED_EXIT" ]; then
    exit 0
fi
echo "expected exit $EXPECTED_EXIT, got $actual" >&2
exit 1
