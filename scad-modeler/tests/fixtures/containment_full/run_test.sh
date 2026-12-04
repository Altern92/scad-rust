#!/bin/sh
# A 2 mm cube fully inside solid material must fail; the same cube in a closed hollow cavity passes.
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
bin=${SCAD_CHECK_BIN:-scad-check}
out=$("$bin" check-collisions "$here/small.stl" "$here/large.stl" 2>&1) && rc=0 || rc=$?
[ "$rc" -eq 3 ] || { echo "containment_full: expected defect exit 3, got $rc" >&2; echo "$out" >&2; exit 1; }
case "$out" in *"UNINTENDED INTERFERENCE"*) ;; *) echo "containment_full: expected interference report" >&2; echo "$out" >&2; exit 1;; esac
out=$("$bin" check-collisions "$here/small.stl" "$here/hollow.stl" 2>&1) && rc=0 || rc=$?
[ "$rc" -eq 0 ] || { echo "containment_full: expected cavity control exit 0, got $rc" >&2; echo "$out" >&2; exit 1; }
echo "containment_full: solid containment fails and hollow cavity passes"
