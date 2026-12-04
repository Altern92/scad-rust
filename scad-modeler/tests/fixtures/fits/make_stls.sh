#!/bin/sh
# Render fit or separated-box meshes with the fixture's OpenSCAD model.
set -eu
out=$1 source=$(dirname "$0")/fit_mesh.scad
mkdir -p "$out"
if [ "$2" = near ]; then
    kind=near gap=$3
    parts='blk_a blk_b'
    for part in $parts; do
        openscad -q --backend=Manifold -D 'KIND="near"' -D "GAP=$gap" \
            -D "PART=\"$part\"" -o "$out/$part.stl" "$source" >/dev/null 2>&1 || exit 1
    done
else
    peg_d=$2 hole_d=$3
    solid=${4:-0}
    openscad -q --backend=Manifold -D "PEG_D=$peg_d" -D "PART=\"peg\"" \
        -o "$out/peg.stl" "$source" >/dev/null 2>&1 || exit 1
    openscad -q --backend=Manifold -D "HOLE_D=$hole_d" -D "SOLID=$solid" -D 'PART="plate"' \
        -o "$out/plate.stl" "$source" >/dev/null 2>&1 || exit 1
fi
