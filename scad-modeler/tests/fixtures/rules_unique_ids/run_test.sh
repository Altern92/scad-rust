#!/usr/bin/env bash
# 2026-11-18: P23 added a rule as R-23, which already existed (design constraints, manual); nothing failed.
# check_rules now refuses a manifest with a repeated id (exit 4); the real manifest must load.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
R="check-rules"; M="$SCAD_MODELER_SCRIPTS/../rules_manifest.yaml"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
out=$("$SCAD_CHECK_BIN" "$R" --project-dir "$tmp" --manifest "$M" 2>&1); rc=$?
grep -q <<< "$out" "duplicate rule id" && { echo "real manifest has duplicate ids: $out" >&2; exit 1; }
[ "$rc" -ne 4 ] || { echo "real manifest refused: $out" >&2; exit 1; }
printf 'rules:\n  - {id: R-1, rule: a, applies: always, kind: manual, gate: null}\n  - {id: R-1, rule: b, applies: always, kind: manual, gate: null}\n' > "$tmp/m.yaml"
out=$("$SCAD_CHECK_BIN" "$R" --project-dir "$tmp" --manifest "$tmp/m.yaml" 2>&1); rc=$?
[ "$rc" -eq 4 ] && grep -q <<< "$out" "duplicate rule id(s).*R-1" || { echo "duplicate not refused: rc $rc $out" >&2; exit 1; }
exit 0
