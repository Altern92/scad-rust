#!/bin/sh
# Render the bearing and housing geometry used by this fit fixture.
set -eu
out=$1 depth=$2 source=$(dirname "$0")/seat.scad
mkdir -p "$out"
for part in housing bearing; do
    openscad -q --backend=Manifold -D "DEPTH=$depth" -D "PART=\"$part\"" \
        -o "$out/$part.stl" "$source" >/dev/null 2>&1 || exit 1
done
