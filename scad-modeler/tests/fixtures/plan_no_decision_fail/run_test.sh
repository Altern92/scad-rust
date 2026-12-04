#!/usr/bin/env bash
# check_plan's core claim is that comparing options without choosing one is
# not planning. An unfilled copy of the template has two architecture options
# and no Confirmed Decision row -- exactly that state.
set -uo pipefail

SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-$HOME/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
cp "$SCAD_MODELER_SCRIPTS/../templates/plan.md" plan.md
out=$("$SCAD_CHECK_BIN" check-plan --plan plan.md 2>&1)
actual=$?
rm -f plan.md
if [ "$actual" -ne 3 ]; then
    echo "expected exit 3 on a plan with no Confirmed Decision, got $actual" >&2
    echo "$out" >&2
    exit 1
fi
grep -q <<< "$out" "Decision" || {
    echo "expected the failure to name the missing Decision row, got:" >&2; echo "$out" >&2; exit 1; }
exit 0
