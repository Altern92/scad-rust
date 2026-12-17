#!/usr/bin/env bash
# Proves check-connectivity PASSES a two-shell part when the part declares
# "// EXPECTED_BODIES: 2" -- the declared escape hatch from the default-on rule.
set -uo pipefail
OPENSCAD=${OPENSCAD:-openscad}
EXPECTED_EXIT=0
"$OPENSCAD" --backend=Manifold --render -o part.stl part.scad >/dev/null 2>&1
out=$("$SCAD_CHECK_BIN" check-connectivity --stl part.stl --scad part.scad 2>&1)
actual=$?
rm -f part.stl
if [ "$actual" -ne "$EXPECTED_EXIT" ]; then
    echo "expected exit $EXPECTED_EXIT, got $actual" >&2
    echo "$out" >&2
    exit 1
fi
grep -q "^OK: part\\.stl is 2 connected bodies (expected 2)\\." <<< "$out" || { echo "expected connectivity PASS, got:" >&2; echo "$out" >&2; exit 1; }
exit 0
