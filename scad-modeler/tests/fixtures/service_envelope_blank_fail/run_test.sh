#!/usr/bin/env bash
# check_service_envelope exists to force every field to be explicitly
# stated. An UNFILLED copy of the skill's own template is the cleanest
# possible reproduction of exactly that failure -- and it doubles as a guard
# on the template: if a field is ever added to templates/service_envelope.md
# with a pre-filled value, this fixture stops failing and says so.
set -uo pipefail

SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-$HOME/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
cp "$SCAD_MODELER_SCRIPTS/../templates/service_envelope.md" envelope.md
out=$("$SCAD_CHECK_BIN" check-service-envelope --envelope envelope.md 2>&1)
actual=$?
rm -f envelope.md
if [ "$actual" -ne 1 ]; then
    echo "expected exit 1 on an unfilled template, got $actual" >&2
    echo "$out" >&2
    exit 1
fi
grep -qi <<< "$out" "blank\|missing" || {
    echo "expected the failure to name blank fields, got:" >&2; echo "$out" >&2; exit 1; }
exit 0
