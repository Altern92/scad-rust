#!/bin/sh
# The Rust CLI validates environment readiness before any geometry gate.
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
mkdir -p "$tmp/project/parts"
printf 'cube(10);\n' > "$tmp/project/parts/cube.scad"
if out=$("$SCAD_CHECK_BIN" env-gate --project-dir "$tmp/project" --openscad "$tmp/no-openscad" 2>&1); then rc=0; else rc=$?; fi
[ "$rc" -eq 5 ] || { echo "expected env-gate exit 5, got $rc" >&2; echo "$out" >&2; exit 1; }
printf '%s\n' "$out" | grep -q '^CHECK_RESULT env=FAIL' || { echo "missing env=FAIL" >&2; echo "$out" >&2; exit 1; }
[ "$(printf '%s\n' "$out" | grep -c '^CHECK_RESULT ')" -eq 1 ] || { echo "unexpected later gate result" >&2; echo "$out" >&2; exit 1; }
printf '%s\n' "$out" | grep -q 'OpenSCAD' || { echo "missing OpenSCAD cause" >&2; echo "$out" >&2; exit 1; }
