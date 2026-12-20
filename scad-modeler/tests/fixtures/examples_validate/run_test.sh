#!/usr/bin/env bash
# P82: every shipped example under scad-modeler/examples/ must pass `scad-check validate --all` with the current
# checkers, so the examples cannot rot when a rule tightens. Each example is validated in a temporary copy (the
# repository stays clean). Negative case: gear_reduction with the spur's declared axis moved off its real axis
# (38.5 mm, the jamming m*(z1+z2)/2 distance) must FAIL (validate exit 1, see `scad-check list --exit-map`), proving the gate can fail.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
if ! command -v openscad >/dev/null 2>&1; then
    [ "${SCAD_TEST_REQUIRE_TOOLS:-0}" = 1 ] && { echo "FAIL examples_validate: openscad is missing" >&2; exit 1; }
    echo "SKIP examples_validate: openscad is missing"; exit 0
fi
examples="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../examples" && pwd)"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
fail=0; count=0
for dir in "$examples"/*/; do
    name=$(basename "$dir")
    # Workflow examples exercise scad-check projects in their task subdirectories;
    # the parent is not itself a project root.
    [ "$name" != agent-loop ] || continue
    count=$((count + 1))
    cp -R "$dir" "$tmp/$name"
    out=$(cd "$tmp/$name" && "$SCAD_CHECK_BIN" validate --all 2>&1); r=$?
    if [ $r -ne 0 ] || ! grep -q "All executed checks passed" <<< "$out"; then
        echo "example $name: validate --all exit $r, expected 0 with all checks passed" >&2
        grep -E "CHECK_RESULT .*=(FAIL|INCONCLUSIVE|DEGRADED)|^FAIL|ERROR" <<< "$out" | head -20 >&2
        fail=1
    fi
done
[ $count -gt 0 ] || { echo "no examples found under $examples" >&2; exit 1; }
neg="$tmp/negative"; cp -R "$examples/gear_reduction" "$neg"
sed -i.bak 's/38\.8453/38.5/' "$neg/joints.json" && rm "$neg/joints.json.bak"
grep -q '38\.5,' "$neg/joints.json" || { echo "negative case: could not move the spur axis in joints.json" >&2; exit 1; }
out=$(cd "$neg" && "$SCAD_CHECK_BIN" validate --all 2>&1); r=$?
if [ $r -ne 1 ] || ! grep -q "CHECK_RESULT mechanics=FAIL" <<< "$out"; then
    echo "negative case: spur axis 0.345 mm off must FAIL mechanics with validate exit 1, got exit $r" >&2
    grep "CHECK_RESULT" <<< "$out" | head -40 >&2; fail=1
fi
[ $fail -eq 0 ] && echo "examples_validate: $count example(s) validate; negative case FAILs"
exit $fail
