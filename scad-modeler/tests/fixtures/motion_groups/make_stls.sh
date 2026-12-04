#!/bin/sh
# Reference STLs from the Python fixture; the optional cable tray (unassigned part) is rendered.
set -eu
out=$1
sensor_in=$2
tray=${3:-}
mkdir -p "$out"
cp "$(dirname "$0")/reference/$sensor_in/"*.stl "$out/"
if [ -n "$tray" ]; then
    printf 'translate([0,30,0]) cube([200,10,5]);\n' > "$out/cable_tray.scad"
    "${OPENSCAD:-openscad}" -o "$out/cable_tray.stl" "$out/cable_tray.scad" >/dev/null 2>&1
    rm -f "$out/cable_tray.scad"
fi
