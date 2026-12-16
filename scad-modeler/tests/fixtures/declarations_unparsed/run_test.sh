#!/usr/bin/env bash
# P26 / AC-15 (Fable audit e8): validate_scad.sh greps a declaration loosely and runs its checker;
# the checker's strict parser read nothing and printed "skipping" with exit 0, so a placeholder
# `// EXPECTED_BBOX: [L, W, H]` passed as a measured size. An unreadable declaration is a FAIL.
set -uo pipefail
scratch_root="${CARGO_TARGET_DIR:-${TMPDIR:-/tmp}}/178"
mkdir -p "$scratch_root" || exit 1
tmp=$(mktemp -d "$scratch_root/declarations-unparsed.XXXXXX") || exit 1
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"; mkdir -p parts
fail=0
printf 'cube(10);\n' > render.scad
openscad --backend=Manifold -o a.stl render.scad 2>/dev/null || openscad -o a.stl render.scad 2>/dev/null
[ -s a.stl ] || { echo "setup: could not render a.stl" >&2; exit 1; }
chk() {  # $1 script, $2 decl line, $3 want rc (non-zero) or 0
    checker=$(printf '%s' "$1" | sed 's/_/-/g')
    printf '%s\ncube(10);\n' "$2" > a.scad
    o=$("$SCAD_CHECK_BIN" "$checker" --stl a.stl --scad a.scad 2>&1); r=$?
    if [ "$3" = 0 ]; then
        [ $r -eq 0 ] || { echo "$1 '$2': want pass, got $r: $o" >&2; fail=1; }
    else
        [ $r -ne 0 ] && grep -q <<< "$o" "cannot read declaration" || { echo "$1 '$2': unreadable declaration passed (rc $r): $o" >&2; fail=1; }
    fi
}
chk check-dimensions '// EXPECTED_BBOX: [L, W, H]' 1
chk check-dimensions '// EXPECTED_BBOX: [10, 10, 10]' 0
chk check-dimensions '// EXPECTED_BBOX_TOL: 0.01' 0
chk check-topology '// EXPECTED_THROUGH_HOLES: none' 1
chk check-topology '// EXPECTED_THROUGH_HOLES: 0' 0
chk check-features '// EXPECTED_HOLE: [0, 0, 5, "Z", d]' 1
chk check-sensitivity '// SENSITIVE_TO: 3mm' 1
exit $fail
