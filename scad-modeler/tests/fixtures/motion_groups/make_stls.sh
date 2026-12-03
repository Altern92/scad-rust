#!/bin/sh
set -eu
out=$1
sensor_in=$2
tray=${3:-}
openscad_bin=${OPENSCAD:-openscad}
mkdir -p "$out"
box() {
    name=$1; x0=$2; y0=$3; z0=$4; x1=$5; y1=$6; z1=$7
    src="$out/$name.scad"
    printf 'translate([%s,%s,%s]) cube([%s,%s,%s]);\n' \
        "$x0" "$y0" "$z0" "$((x1-x0))" "$((y1-y0))" "$((z1-z0))" > "$src"
    "$openscad_bin" -o "$out/$name.stl" "$src" >/dev/null 2>&1
    rm -f "$src"
}
box rail 0 0 0 200 20 10
box carriage_plate 0 0 11 30 20 15
box carriage_block 5 5 15 25 15 30
if [ "$sensor_in" = in ]; then
    box home_sensor 120 5 20 130 15 28
else
    box home_sensor 120 5 30 130 15 40
fi
if [ -n "$tray" ]; then box cable_tray 0 30 0 200 40 5; fi
