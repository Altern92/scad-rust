#!/bin/sh
set -eu
out=$1
openscad_bin=${OPENSCAD:-openscad}
mkdir -p "$out"
src="$out/relations.scad"
cat > "$src" <<'SCAD'
$fn=64;
part=is_undef(part)?"":part;
module arm() { translate([10,0,0]) union() { translate([10,5,2.5]) cube([20,10,5],center=true); translate([2.5,5,10]) cube([5,10,20],center=true); } }
if(part=="base") difference(){translate([-20,-20,0]) cube([40,40,20]); translate([-15,-15,17]) cube([30,30,4]);}
if(part=="lid_ok") translate([-14.8,-14.8,17]) cube([29.6,29.6,3]);
if(part=="lid_proud") translate([-14.8,-14.8,17.3]) cube([29.6,29.6,3]);
if(part=="plate") difference(){translate([85,-15,0]) cube([30,30,10]); translate([100,0,-1]) cylinder(r=5,h=12);}
if(part=="peg_ok") translate([100,0,0]) cylinder(r=4.9,h=20);
if(part=="peg_off") translate([100.3,0,0]) cylinder(r=4.9,h=20);
if(part=="peg_tilt") translate([100,0,5]) rotate([2,0,0]) translate([-100,0,-5]) translate([100,0,0]) cylinder(r=4.9,h=20);
if(part=="plate2") difference(){translate([170,-15,0]) cube([60,30,10]); translate([185,0,-1]) cylinder(r=5,h=12); translate([215,0,-1]) cylinder(r=5,h=12);}
if(part=="peg2") translate([185,0,0]) cylinder(r=4.9,h=20);
if(part=="wall") translate([299,-20,0]) cube([2,40,40]);
if(part=="bracket_ok") translate([310,-20,0]) cube([40,40,2]);
if(part=="bracket_tilt") translate([330,0,1]) rotate([0,3,0]) translate([-330,0,-1]) translate([310,-20,0]) cube([40,40,2]);
if(part=="cube") translate([395,-5,0]) cube([10,10,10]);
if(part=="arm_r") arm();
if(part=="arm_l") mirror([1,0,0]) arm();
if(part=="arm_bad") translate([-40,0,0]) arm();
SCAD
for name in base lid_ok lid_proud plate peg_ok peg_off peg_tilt plate2 peg2 wall bracket_ok bracket_tilt cube arm_r arm_l arm_bad; do
    "$openscad_bin" --backend=Manifold -o "$out/$name.stl" -D "part=\"$name\"" "$src" >/dev/null 2>&1 || exit 1
done
rm -f "$src"
