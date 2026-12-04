#!/bin/sh
# Use the frozen Python-reference strength meshes.
set -eu
out=$1
mkdir -p "$out"
cp "$(dirname "$0")/reference/strength/"*.stl "$out/"
