#!/bin/sh
# Use frozen Python-reference meshes for the host plate and mount leg.
set -eu
out=$1 reliefs=$2 holes=$3 extra=${4:-0}
mkdir -p "$out"
if [ "$extra" -eq 1 ]; then ref=../fasteners_mount_covers_host_hole_fail/reference/covered_hole
elif [ "$holes" -eq 0 ]; then ref=../fasteners_mount_unfastened_fail/reference/unfastened
elif [ "$reliefs" -eq 0 ]; then ref=reference/no_reliefs
else ref=reference/reliefs
fi
cp "$(dirname "$0")/$ref/"*.stl "$out/"
