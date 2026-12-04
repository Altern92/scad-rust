#!/usr/bin/env bash
# P11 / AC-12, AC-13 (2026-11-01): docs name only scripts and flags that exist.
# AC-13 proves the check can fail: a temp copy with a fake script, then a fake flag.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
export SCAD_CHECK_BIN
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
R="$(cd "$here/../../../.." && pwd)"
C="$here/docs_match_code.sh"
sh "$C" "$R" || exit 1
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
copy() { mkdir -p "$1"; for s in openscad-cad scad-modeler openscad-organic insert-from-photo; do
    [ -d "$R/$s" ] && rsync -aL --exclude build --exclude tests "$R/$s/" "$1/$s/"; done; }
before=$(cat "$R"/*/SKILL.md | shasum)
copy "$tmp/r"
echo 'Run `scad-check check-nonexistent` first.' >> "$tmp/r/openscad-cad/SKILL.md"
sh "$C" "$tmp/r" >/dev/null && { echo "AC-13: fake script not caught" >&2; exit 1; }
copy "$tmp/r2"
echo 'Run `scad-check check-dimensions --no-such-flag x`.' >> "$tmp/r2/openscad-cad/SKILL.md"
sh "$C" "$tmp/r2" >/dev/null && { echo "AC-13: fake flag not caught" >&2; exit 1; }
# The copies must be real files: installed skills are symlinks, and appending to a
# copied symlink once wrote the fake lines into the live openscad-cad/SKILL.md.
[ "$(cat "$R"/*/SKILL.md | shasum)" = "$before" ] || { echo "mutation leaked into the real docs under $R" >&2; exit 1; }
exit 0
