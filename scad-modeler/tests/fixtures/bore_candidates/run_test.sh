#!/usr/bin/env bash
# P3 (2026-11-01): bores.json was written by hand or not at all (bore_reachability SKIP
# on 10 of 11 real projects, B class 22 incidents). bore-candidates reads the CSG
# tree and lists every subtracted cylinder as a bores.json entry, in part-local
# coordinates, for a human to keep or delete. A later union that refills a cut is then
# caught by check_bore_reachability on the generated file.
set -uo pipefail
G="$SCAD_CHECK_BIN"; B="$SCAD_CHECK_BIN"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
cat > "$tmp/plate.scad" <<'S'
$fn=32;
difference(){
  union(){ cube([40,20,5]); translate([0,0,5]) cylinder(d=4,h=3); }      // added cylinder: not a bore
  translate([10,10,-1]) cylinder(d=5,h=7);                                 // vertical through
  translate([30,10,2.5]) rotate([0,90,0]) cylinder(d=3,h=20,center=true);  // horizontal, centered
}
S
out=$("$G" bore-candidates --scad "$tmp/plate.scad" 2>&1) || die "generator failed"
echo "$out" > "$tmp/bores.json"
test "$(grep -c '"diameter":' "$tmp/bores.json")" -eq 2 || die "expected two bore candidates"
grep -q '"part": "plate"' "$tmp/bores.json" || die "candidate part name missing"
grep -Eq '"diameter": 5([.]0+)?' "$tmp/bores.json" || die "vertical bore diameter missing"
grep -Eq '"diameter": 3([.]0+)?' "$tmp/bores.json" || die "horizontal bore diameter missing"
grep -q -- '-0.95' "$tmp/bores.json" || die "vertical bore start missing"
grep -q '5.95' "$tmp/bores.json" || die "vertical bore end missing"
grep -q '39.95' "$tmp/bores.json" || die "horizontal bore end missing"
grep -q '20.05' "$tmp/bores.json" || die "horizontal bore start missing"
openscad -q -o "$tmp/plate.stl" "$tmp/plate.scad"
out=$("$B" check-bore-reachability --bores "$tmp/bores.json" "$tmp/plate.stl" 2>&1) || die "open bores reported blocked"
# a later union refills the vertical bore with a 0.4 mm skin
sed 's#^}$#}\ntranslate([7,7,4.6]) cube([6,6,0.4]);#' "$tmp/plate.scad" > "$tmp/sealed.scad"
mkdir -p "$tmp/sealed"; openscad -q -o "$tmp/sealed/plate.stl" "$tmp/sealed.scad"  # same part name: bores match parts exactly (P26)
out=$("$B" check-bore-reachability --bores "$tmp/bores.json" "$tmp/sealed/plate.stl" 2>&1); rc=$?
[ "$rc" -eq 3 ] || die "sealed bore not caught (exit $rc)"
exit 0
