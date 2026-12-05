#!/bin/sh
# A declared press fit whose depth is in range but which swallows a thin part whole must fail;
# a real 0.2 mm surface interference with the same declaration passes.
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
bin=${SCAD_CHECK_BIN:-scad-check}
out=$("$bin" check-collisions --expected-contacts "$here/joints.json" "$here/plate.stl" "$here/block.stl" 2>&1) && rc=0 || rc=$?
[ "$rc" -eq 3 ] || { echo "press_fit_swallowed: expected exit 3, got $rc" >&2; echo "$out" >&2; exit 1; }
case "$out" in *"IMPLAUSIBLE DECLARED OVERLAP"*) ;; *) echo "press_fit_swallowed: expected implausible-overlap report" >&2; echo "$out" >&2; exit 1;; esac
out=$("$bin" check-collisions --expected-contacts "$here/joints.json" "$here/cap.stl" "$here/block.stl" 2>&1) && rc=0 || rc=$?
[ "$rc" -eq 0 ] || { echo "press_fit_swallowed: expected surface press-fit control exit 0, got $rc" >&2; echo "$out" >&2; exit 1; }
echo "press_fit_swallowed: swallowed plate fails and surface press fit passes"
