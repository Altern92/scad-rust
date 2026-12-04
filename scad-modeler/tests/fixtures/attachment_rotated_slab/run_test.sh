#!/bin/sh
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-scad-check}
out=$("$SCAD_CHECK_BIN" check-attachment --attachments "$here/attachments.json" "$here/rotated_slab.stl" 2>&1) || rc=$?
rc=${rc:-0}
[ "$rc" -eq 3 ] || { echo "rotated plain slab: expected FAIL exit 3, got $rc" >&2; echo "$out" >&2; exit 1; }
case "$out" in *"bare block"*"Hint: model the attachment feature"*) ;;
  *) echo "rotated plain slab: expected bare-block hint" >&2; echo "$out" >&2; exit 1;;
esac
if out=$("$SCAD_CHECK_BIN" check-attachment --attachments "$here/control.json" "$here/boss_control.stl" 2>&1); then
    rc=0
else
    rc=$?
fi
[ "$rc" -eq 0 ] || { echo "boss control: expected PASS exit 0, got $rc" >&2; echo "$out" >&2; exit 1; }
case "$out" in *"OK: all 1 declared attachment point(s)"*) ;;
  *) echo "boss control: expected attachment PASS" >&2; echo "$out" >&2; exit 1;;
esac
echo "attachment_rotated_slab: rotated plain box is rejected as a feature"
