#!/usr/bin/env bash
# Proves check-features passes a hole whose across-flats size matches the
# declared target once the facet resolution is fine enough.
set -uo pipefail
OPENSCAD=${OPENSCAD:-openscad}
EXPECTED_EXIT=0
"$OPENSCAD" --backend=Manifold --render -o part.stl part.scad >/dev/null 2>&1
out=$("$SCAD_CHECK_BIN" check-features --stl part.stl --scad part.scad 2>&1)
actual=$?
rm -f part.stl
if [ "$actual" -ne "$EXPECTED_EXIT" ]; then
    echo "expected exit $EXPECTED_EXIT, got $actual" >&2
    echo "$out" >&2
    exit 1
fi
grep -q "^OK: 1 declared hole(s) within 0.05 mm across-flats\\." <<< "$out" || { echo "expected features PASS, got:" >&2; echo "$out" >&2; exit 1; }
exit 0
