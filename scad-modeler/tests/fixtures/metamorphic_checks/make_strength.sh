#!/bin/sh
# Render the strength fixture meshes from OpenSCAD CSG.
set -eu
out=$1 source=$(dirname "$0")/strength_mesh.scad
mkdir -p "$out"
for name in blk_good blk_knurl blk_shallow blk_wall blk_step blk_slit bar_x6 bar_x3 bar_z6 bar_gap; do
    openscad -q --backend=Manifold -D "NAME=\"$name\"" -o "$out/$name.stl" "$source" \
        >/dev/null 2>&1 || exit 1
done
