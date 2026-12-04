#!/usr/bin/env bash
# P75 (P57 rest): check-drawing labels a hole at its stated EXPECTED_HOLE centre but reads it back
# against the mesh, so a hole moved in the geometry must FAIL; a detail view around the hole
# carries its diameter; a section view draws the edges of material behind the cut.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT; cd "$tmp"
die() { echo "$1" >&2; echo "${out:-}" | tail -20 >&2; exit 1; }
mkdir -p parts build
part() { # $1 = hole x in the geometry; the declaration always says x = 10
    printf '// EXPECTED_HOLE: [10, 10, 2.5, "Z", 6]\ndifference() { union() { cube([30, 20, 5]); translate([20, 14, 5]) cube([10, 6, 5]); } translate([%s, 10, -1]) cylinder(d=6, h=7, $fn=96); }\n' "$1" > parts/plate.scad
    openscad -q --backend=Manifold -o build/plate.stl parts/plate.scad >/dev/null 2>&1 || die "render failed"
}
printf '{"parts": {"plate": {"sections": [{"name": "A", "axis": "Y", "at": 10}], "details": [{"letter": "B", "view": "top", "center": [10, 10], "radius": 5, "scale": 2}]}}}\n' > drawing.json
run() { out=$("$SCAD_CHECK_BIN" check-drawing --part plate 2>&1); r=$?; }
part 10; run; [ $r -eq 0 ] || die "baseline: hole at its stated centre should PASS (rc $r)"
grep -q 'data-dim="B_H1_D">Ø6' build/drawings/plate.svg || die "detail view B lacks the hole diameter"
grep -q 'class="EDGES_SECTION_A"' build/drawings/plate.svg || die "section A draws no edges behind the cut"
rm -rf build/drawings
part 12; run; [ $r -ne 0 ] && grep -q FAIL <<< "$out" || die "hole moved 2 mm from its stated centre: not FAIL (rc $r)"
echo "drawing_hole_section_detail: OK"
