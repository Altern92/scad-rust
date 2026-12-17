#!/usr/bin/env bash
# Proves check-dimensions passes a part whose rendered bbox matches its
# declared "// EXPECTED_BBOX:".
set -uo pipefail
OPENSCAD=${OPENSCAD:-openscad}
EXPECTED_EXIT=0
"$OPENSCAD" --backend=Manifold --render -o part.stl part.scad >/dev/null 2>&1
out=$("$SCAD_CHECK_BIN" check-dimensions --stl part.stl --scad part.scad 2>&1)
actual=$?
rm -f part.stl
if [ "$actual" -ne "$EXPECTED_EXIT" ]; then
    echo "expected exit $EXPECTED_EXIT, got $actual" >&2
    echo "$out" >&2
    exit 1
fi
grep -q "^OK: part\\.stl bbox" <<< "$out" || { echo "expected dimensions PASS, got:" >&2; echo "$out" >&2; exit 1; }
exit 0
