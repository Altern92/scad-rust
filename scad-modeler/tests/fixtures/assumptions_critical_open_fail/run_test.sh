#!/usr/bin/env bash
# Proves check-assumptions FAILS when a Critical row is still Open, while
# allowing an Ordinary row in the same state. The Ordinary row is deliberate:
# a check that fails on every open row would be unusable, and the distinction
# between Critical and Ordinary is the whole point of the table.
set -uo pipefail
out=$("$SCAD_CHECK_BIN" check-assumptions --calc calculations.md 2>&1)
actual=$?
if [ "$actual" -ne 3 ]; then
    echo "expected exit 3, got $actual" >&2
    echo "$out" >&2
    exit 1
fi
grep -q <<< "$out" "2 CRITICAL" || {
    echo "expected exactly 2 unresolved Critical rows, got:" >&2; echo "$out" >&2; exit 1; }
grep -q <<< "$out" "D3" && {
    echo "the Ordinary/Open row must not be reported as unresolved" >&2; echo "$out" >&2; exit 1; }
exit 0
