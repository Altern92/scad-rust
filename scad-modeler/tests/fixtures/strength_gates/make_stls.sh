#!/bin/sh
set -eu
out=$1
openscad_bin=${OPENSCAD:-openscad}
mkdir -p "$out"
src="$out/strength.scad"
cat > "$src" <<'SCAD'
$fn=96;
part=is_undef(part)?"":part;
module block(){translate([-10,-10,0]) cube([20,20,15]);}
module hole(d,z0=8.29,z1=15.01,x=0){translate([x,0,z0]) cylinder(d=d,h=z1-z0);}
module bar(size,axis="x",gap=false){
  if(axis=="x") difference(){translate([0,-size/2,-size/2]) cube([50,size,size]); if(gap) translate([23,-size/2-1,-size/2-1]) cube([4,size+2,size+2]);}
  else translate([-size/2,-size/2,0]) cube([size,size,50]);
}
if(part=="blk_good") difference(){block();hole(4.2);}
if(part=="blk_knurl") difference(){block();hole(4.6);}
if(part=="blk_shallow") difference(){block();hole(4.2,9.09,15.01);}
if(part=="blk_wall") difference(){block();hole(4.2,8.29,15.01,6.9);}
if(part=="blk_step") difference(){block();union(){hole(6.0,12.6,15.01);hole(4.2);}}
if(part=="blk_slit") difference(){block();union(){hole(4.2);rotate([0,0,15]) translate([-0.4,-12,0.8]) cube([0.8,12,15]);}}
if(part=="bar_x6") bar(6);
if(part=="bar_x3") bar(3);
if(part=="bar_z6") bar(6,"z");
if(part=="bar_gap") bar(6,"x",true);
SCAD
for name in blk_good blk_knurl blk_shallow blk_wall blk_step blk_slit bar_x6 bar_x3 bar_z6 bar_gap; do
    "$openscad_bin" --backend=Manifold -o "$out/$name.stl" -D "part=\"$name\"" "$src" >/dev/null 2>&1 || exit 1
done
rm -f "$src"
