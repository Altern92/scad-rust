#!/usr/bin/env bash
# P27 (Fable calculation audit): AC-1 oblique bending, AC-2 insert blind depth not rounded up
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"; S="check-strength"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT; cd "$tmp"
fail=0
mkdir -p a/build/positioned; cp "$here/s1/bar.stl" a/build/positioned/
st() { cp "$here/s1/$1.json" a/loads.json; o=$("$SCAD_CHECK_BIN" "$S" --project-dir a 2>&1); r=$?; v=$(grep -oE '[0-9.]+ MPa' <<< "$o" | head -1 | cut -d' ' -f1); }
st z; sz=$v; st y; sy=$v; st yz; syz=$v
# corner stresses of a rectangle add: the oblique case must be sigma_z + sigma_y (27.3 + 2.7), not either alone
# hand values, bar 20 (y) x 2 (z), M = 7.3 N x 50 mm: sigma_z = 365 * 1 / (20*2^3/12), sigma_y = 365 * 10 / (2*20^3/12)
{ [ $r -ne 0 ] && awk -v z="$sz" -v y="$sy" -v yz="$syz" 'BEGIN { exit !( ((z-27.375)^2 <= (0.02*27.375)^2) && ((y-2.7375)^2 <= (0.02*2.7375)^2) && ((yz-30.1125)^2 <= (0.02*30.1125)^2) ) }'; } \
    || { echo "AC-1: oblique load $syz MPa != sigma_z $sz + sigma_y $sy (rc $r): $o" >&2; fail=1; }
for h in 655 670; do
    rm -rf b; mkdir -p b/build/positioned; cp "$here/s2/blk_$h.stl" b/build/positioned/blk.stl; cp "$here/s2/fasteners.json" b/
    o=$("$SCAD_CHECK_BIN" "$S" --project-dir b 2>&1); r=$?
    if [ $h = 655 ]; then [ $r -ne 0 ] && grep -q "blind depth" <<< "$o" || { echo "AC-2: 6.55 mm hole passed: $o" >&2; fail=1; }
    else grep -q "blind depth" <<< "$o" && { echo "AC-2: 6.7 mm hole flagged: $o" >&2; fail=1; }; fi
done
exit $fail
