#!/usr/bin/env bash
# A run must leave evidence it happened, and must name the next command.
#
# Two failures this guards against, both measured 2026-09-12.
#
# 1. A validated project and a never-validated one were indistinguishable by
#    looking at it. The only record was a central log in ~/.claude that nothing
#    in the project referenced, so a stale PASS and a fresh one read the same.
#
# 2. The next command lived 600 lines into SKILL.md. An agent skipped it: it ran
#    one checker by hand, called the work done, and shipped a part that
#    check_connectivity fails immediately. Documentation is remembered or not;
#    the last line of output is read.
#
# The state file also records a hash per source, so "this was validated" can be
# told apart from "this was validated before someone edited params.scad".
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-$HOME/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}

proj=$(mktemp -d)
mkdir -p "$proj/parts"
printf '%s\n' '$fa = 2; $fs = 0.3;' > "$proj/params.scad"
printf 'cube([10, 10, 10]);\n' > "$proj/parts/box.scad"

out=$( cd "$proj" && "$SCAD_CHECK_BIN" validate --all 2>&1 )
code=$?

# --- 1. the next command is named in the output -----------------------------
grep -q <<< "$out" "scad-check check-rules --project-dir" || {
    echo "the run does not name scad-check check-rules -- the next step is invisible:" >&2
    echo "$out" | tail -6 >&2
    rm -rf "$proj"; exit 1; }

# --- 2. the state file exists and is well-formed ----------------------------
state="$proj/build/.validation_state.json"
[ -f "$state" ] || {
    echo "no build/.validation_state.json -- the run left no trace:" >&2
    rm -rf "$proj"; exit 1; }

for key in when mode verdict coverage sources; do
    grep -Eq "\"$key\"[[:space:]]*:" "$state" || {
        echo "state file is incomplete: missing key: $key" >&2; rm -rf "$proj"; exit 1; }
done
if [ "$code" -eq 0 ]; then want=PASS; else want=FAIL; fi
grep -Eq "\"verdict\"[[:space:]]*:[[:space:]]*\"$want\"" "$state" || {
    echo "state verdict disagrees with exit code $code" >&2; rm -rf "$proj"; exit 1; }
grep -Eq '"[^" ]+"[[:space:]]*:[[:space:]]*"[0-9a-f]{64}"' "$state" || {
    echo "no 64-character source digest recorded" >&2; rm -rf "$proj"; exit 1; }
awk '/"coverage"[[:space:]]*:/ { in_cov=1; next } in_cov && /}/ { in_cov=0 } in_cov { for (i=1;i<=NF;i++) if ($i ~ /[1-9][0-9]*/) found=1 } END { exit !found }' "$state" || {
    echo "coverage is all zeros" >&2; rm -rf "$proj"; exit 1; }

rm -rf "$proj"
exit 0
