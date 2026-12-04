#!/bin/sh
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-scad-check}

if out=$("$SCAD_CHECK_BIN" check-bore-reachability --bores "$here/bores.json" "$here/obstructed.stl" 2>&1); then
    rc=0
else
    rc=$?
fi
[ "$rc" -eq 3 ] || { echo "obstructed seat: expected FAIL exit 3, got $rc" >&2; echo "$out" >&2; exit 1; }
case "$out" in *"BLOCKED:"*"obstructed.stl"*"inferred) diameter"*"Hint:"*) ;;
    *) echo "obstructed seat: expected named obstruction and inferred-diameter hint" >&2; echo "$out" >&2; exit 1;;
esac

if out=$("$SCAD_CHECK_BIN" check-bore-reachability --bores "$here/clean_bore.json" "$here/clean.stl" 2>&1); then
    rc=0
else
    rc=$?
fi
[ "$rc" -eq 0 ] || { echo "clean seat: expected PASS exit 0, got $rc" >&2; echo "$out" >&2; exit 1; }
case "$out" in *"OK: 1 declared bore(s) clear"*) ;;
    *) echo "clean seat: expected clear bore PASS" >&2; echo "$out" >&2; exit 1;;
esac
echo "seat_obstruction: obstruction FAILs and clean control PASSes"
