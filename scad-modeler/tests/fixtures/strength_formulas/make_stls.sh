#!/bin/sh
set -eu
out=$1
openscad_bin=${OPENSCAD:-openscad}
mkdir -p "$out"
cat > "$out/blk_shear.scad" <<'SCAD'
translate([0,-10,0]) cube([4,20,20]);
SCAD
"$openscad_bin" -o "$out/blk_shear.stl" "$out/blk_shear.scad" >/dev/null 2>&1
rm -f "$out/blk_shear.scad"
