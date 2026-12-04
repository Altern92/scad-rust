#!/usr/bin/env bash
# P1 / AC-8 (2026-11-01): the gate only helps if the agent stops on it. Both
# skills must describe the Rust environment gate and route part validation through
# scad-check validate, rather than running individual checks by hand.
set -uo pipefail
M="$SCAD_MODELER_SCRIPTS/../SKILL.md"; C="$SCAD_MODELER_SCRIPTS/../../openscad-cad/SKILL.md"
fail=0
need() { grep -q -- "$2" "$1" || { echo "$(basename "$(dirname "$1")")/SKILL.md lacks: $2" >&2; fail=1; }; }
need "$M" 'env=FAIL'; need "$M" 'exit 5'
need "$C" 'scad-check env-gate'; need "$C" 'scad-check validate --project-dir PROJECT_DIR part.scad'
grep -nE '^[^#]*scad-check check-(dimensions|features) +--' "$C" && { echo "openscad-cad runs a gating checker by hand (second path)" >&2; fail=1; }
exit $fail
