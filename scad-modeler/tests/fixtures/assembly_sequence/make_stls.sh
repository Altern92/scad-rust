#!/bin/sh
# Render the synthetic assembly members with OpenSCAD into the requested dir.
set -eu
out=$1 case_name=$2 source=$(dirname "$0")/positioned.scad
case "$case_name" in
    open) parts='housing block lid' ;;
    closed|sealed_overlap) parts='housing pin' ;;
    slide) parts='plate_a plate_b' ;;
    press) parts='block pin' ;;
    thinwall) parts='housing pins' ;;
    *) echo "unknown assembly fixture case: $case_name" >&2; exit 2 ;;
esac
mkdir -p "$out"
for part in $parts; do
    openscad -q --backend=Manifold -D "CASE=\"$case_name\"" -D "PART=\"$part\"" \
        -o "$out/$part.stl" "$source" >/dev/null 2>&1 || exit 1
done
