#!/usr/bin/env bash
# P2(b) / AC-3 (2026-11-01). INCIDENTS.md 2026-08-23: unit_1U = 44.5 instead of
# EIA-310's 44.45 put 0.05 mm of error into every rack module.
set -uo pipefail

SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-$HOME/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
out=$("$SCAD_CHECK_BIN" check-scad-lint --project-dir . 2>&1); rc=$?
die() { echo "$1" >&2; echo "$out" >&2; exit 1; }
[ "$rc" -eq 3 ] || die "AC-3: exit $rc, want 3"
grep -q <<< "$out" 'params.scad:2' || die "AC-3: line 2 not named"
grep -q <<< "$out" 'params.scad:3' || die "AC-3: line 3 (rack_u) not named"
grep -q <<< "$out" '44.45' || die "AC-3: exact value not named"
exit 0
