#!/usr/bin/env bash
# P2 / AC-2, AC-4, AC-5 (2026-11-01): literal-only callers, an undef default, the
# exact 44.45, a numeric default every caller overrides (post), a non-standard name and a 44.5 inside a comment/string all pass.
set -uo pipefail

SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-$HOME/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
out=$("$SCAD_CHECK_BIN" check-scad-lint --project-dir . 2>&1); rc=$?
[ "$rc" -eq 0 ] || { echo "want exit 0, got $rc" >&2; echo "$out" >&2; exit 1; }
exit 0
