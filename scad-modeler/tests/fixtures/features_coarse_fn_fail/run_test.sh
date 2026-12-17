#!/usr/bin/env bash
# Proves check-features fails a hole that is undersized ACROSS FLATS because
# the model used a coarse $fn -- invisible to the bounding-box check and to the
# eye, but exactly what a shaft binds on.
set -uo pipefail
OPENSCAD=${OPENSCAD:-openscad}
EXPECTED_EXIT=3
"$OPENSCAD" --backend=Manifold --render -o part.stl part.scad >/dev/null 2>&1
out=$("$SCAD_CHECK_BIN" check-features --stl part.stl --scad part.scad 2>&1)
actual=$?
rm -f part.stl
if [ "$actual" -ne "$EXPECTED_EXIT" ]; then
    echo "expected exit $EXPECTED_EXIT, got $actual" >&2
    echo "$out" >&2
    exit 1
fi
if ! grep -qiE <<< "$out" "feature.*FAIL|FAIL.*feature|undersiz|across.flat"; then
    echo "expected an across-flats undersize report, got:" >&2
    echo "$out" >&2
    exit 1
fi
exit 0
