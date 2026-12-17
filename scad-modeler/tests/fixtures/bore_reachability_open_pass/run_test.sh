#!/usr/bin/env bash
# Proves check-bore-reachability passes when the declared path from outside
# to the seat is actually clear.
set -uo pipefail
OPENSCAD=${OPENSCAD:-openscad}
EXPECTED_EXIT=0
"$OPENSCAD" --backend=Manifold --render -o part.stl part.scad >/dev/null 2>&1
out=$("$SCAD_CHECK_BIN" check-bore-reachability --bores bores.json part.stl 2>&1)
actual=$?
rm -f part.stl
if [ "$actual" -ne "$EXPECTED_EXIT" ]; then
    echo "expected exit $EXPECTED_EXIT, got $actual" >&2
    echo "$out" >&2
    exit 1
fi
grep -q "^OK: 1 declared bore(s) clear along their full path\\." <<< "$out" || { echo "expected bore reachability PASS, got:" >&2; echo "$out" >&2; exit 1; }
exit 0
