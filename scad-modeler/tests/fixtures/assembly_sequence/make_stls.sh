#!/bin/sh
# Use the frozen Python-reference meshes; this fixture does not need a render.
set -eu
out=$1 case_name=$2
case "$case_name" in
    open) parts='housing block lid' ;;
    closed|sealed_overlap) parts='housing pin' ;;
    slide) parts='plate_a plate_b' ;;
    press) parts='block pin' ;;
    thinwall) parts='housing pins' ;;
    *) echo "unknown assembly fixture case: $case_name" >&2; exit 2 ;;
esac
mkdir -p "$out"
cp "$(dirname "$0")/reference/$case_name/"*.stl "$out/"
