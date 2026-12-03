#!/bin/sh
# Render the host plate and mount leg from the fixture's OpenSCAD model.
set -eu
out=$1 reliefs=$2 holes=$3 extra=${4:-0} source=$(dirname "$0")/mount_mesh.scad
mkdir -p "$out"
for part in plate leg; do
    openscad -q --backend=Manifold -D "PART=\"$part\"" -D "RELIEFS=$reliefs" \
        -D "HOLES=$holes" -D "EXTRA=$extra" -o "$out/$part.stl" "$source" \
        >/dev/null 2>&1 || exit 1
done
