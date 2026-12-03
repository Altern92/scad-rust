#!/usr/bin/env bash
# P6 (2026-11-01): openscad-organic had no numeric gate -- "render and look" only.
# PROPORTION lines (from the researched source, before modelling) check bbox ratios
# and slice widths; SILHOUETTE compares the projected outline with a reference image.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
PR="check-proportions"; SI=check-silhouette
V="$SCAD_MODELER_SCRIPTS/validate_scad.sh"
OPENSCAD=${OPENSCAD:-openscad}
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
# a "figure": body 20 wide x 40 tall, head d=12 on top (total height 52)
fig='$fn=48; cylinder(d=20, h=40); translate([0,0,46]) sphere(d=12);'
w() { printf '%s\n%s\n' "$1" "$fig" > "$tmp/f.scad"; "$OPENSCAD" -q -o "$tmp/f.stl" "$tmp/f.scad"; }

w '// PROPORTION: z/x = 2.6 +- 0.05
// PROPORTION: w_x@0.9 / x = 0.55 +- 0.1'
out=$("$SCAD_CHECK_BIN" "$PR" --scad "$tmp/f.scad" --stl "$tmp/f.stl" 2>&1) || die "true proportions failed"
w '// PROPORTION: z/x = 3.0 +- 0.1'
out=$("$SCAD_CHECK_BIN" "$PR" --scad "$tmp/f.scad" --stl "$tmp/f.stl" 2>&1); [ $? -eq 3 ] || die "wrong ratio not FAIL"
echo "$out" | grep -Eq 'measured 2\.(59|60)' || die "measured ratio not printed"
w '// PROPORTION: w_x@0.9 / x = 1.0 +- 0.1'
out=$("$SCAD_CHECK_BIN" "$PR" --scad "$tmp/f.scad" --stl "$tmp/f.stl" 2>&1); [ $? -eq 3 ] || die "wrong head width not FAIL"
w ''; out=$("$SCAD_CHECK_BIN" "$PR" --scad "$tmp/f.scad" --stl "$tmp/f.stl" 2>&1); [ $? -eq 0 ] && grep -q <<< "$out" '^SKIP' || die "undeclared not SKIP"

make_reference() {
    mode=$1; output=$2
    awk -v mode="$mode" 'BEGIN { print "P2\n20 52\n255"; for(y=0;y<52;y++){ for(x=0;x<20;x++){ black=0; if(mode=="ok"){if(y>=12 || ((x-10)^2+(y-6)^2)<=36) black=1} else if(y>=51*y/52 && x>=10-10*y/52 && x<=10+10*y/52) black=1; printf "%d ", black?0:255 } print "" } }' > "$output"
}
make_reference ok "$tmp/ref_ok.pgm"
make_reference bad "$tmp/ref_bad.pgm"
w '// SILHOUETTE: front ref_ok.pgm >= 0.9'
out=$("$SCAD_CHECK_BIN" "$SI" --scad "$tmp/f.scad" --stl "$tmp/f.stl" 2>&1) || die "matching silhouette failed"
w '// SILHOUETTE: front ref_bad.pgm >= 0.9'
out=$("$SCAD_CHECK_BIN" "$SI" --scad "$tmp/f.scad" --stl "$tmp/f.stl" 2>&1); [ $? -eq 3 ] || die "wrong silhouette not FAIL"
grep -q <<< "$out" 'IoU' || die "IoU not printed"
# wired into validate_scad.sh single-file mode
printf '// EXPECTED_BBOX: [20, 20, 52]\n// EXPECTED_THROUGH_HOLES: 0\n// PROPORTION: z/x = 3.0 +- 0.1\n// SILHOUETTE: front ref_bad.pgm >= 0.9\n%s\n' "$fig" > "$tmp/g.scad"
out=$(cd "$tmp" && "$SCAD_CHECK_BIN" validate g.scad 2>&1)
grep -q <<< "$out" '^CHECK_RESULT proportions=FAIL' || die "validate: no proportions=FAIL"
grep -q <<< "$out" '^CHECK_RESULT silhouette=FAIL' || die "validate: no silhouette=FAIL"
exit 0
