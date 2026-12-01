#!/usr/bin/env bash
set -euo pipefail
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
code=0
out=$(SCAD_ENGINE=rust python3 "$SCAD_MODELER_SCRIPTS/env_gate.py"     --project-dir "$scratch" --openscad "$scratch/no-openscad") || code=$?
test "$code" -eq 5
grep -qx 'CHECK_RESULT env=FAIL' <<< "$out"
