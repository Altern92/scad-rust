#!/bin/sh
# Install the frozen Python-reference rigid poses and matching declarations.
set -eu
src=$1 dst=$2 seed=$3 geometry_only=${4:-}
case "$seed" in 1|2|3) ;; *) echo "unknown pose seed: $seed" >&2; exit 2 ;; esac
cp -R "$src" "$dst"
source_name=$(basename "$src")
pose_ref=$seed
[ "$geometry_only" = --geometry-only ] && pose_ref=neg
reference="$(dirname "$0")/reference/transforms/$source_name/$pose_ref"
find "$dst" -type f -name '*.stl' -print | while IFS= read -r mesh; do
    name=$(basename "$mesh")
    [ -s "$reference/$name" ] || { echo "missing reference pose mesh: $reference/$name" >&2; exit 1; }
    cp "$reference/$name" "$mesh"
done
if [ "$geometry_only" != --geometry-only ]; then
    for data in fasteners.json loads.json; do
        [ -f "$dst/$data" ] || continue
        [ -f "$reference/$data" ] || { echo "missing reference pose data: $reference/$data" >&2; exit 1; }
        cp "$reference/$data" "$dst/$data"
    done
fi
