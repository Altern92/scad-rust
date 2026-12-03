#!/usr/bin/env bash
# 2026-11-12 (esp32-macropad, INC-2026-11-12-01): 30 MX switches in a 15 deg plate -- body exactly
# in its cutout, top housing resting on the plate -- read as "penetration depth 5.000 mm" with
# 0.0003 mm^3 overlap. Contact sheets on a TILTED face have an axis-aligned bbox as thick as the
# tilt makes it, and a ring of sheets around a body in its hole has an oriented box 1.5 mm thick.
# src/ is a copy of that project's shell + switch files (simple tilted test cubes do not
# reproduce it: their intersection comes out empty).
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
openscad -q --backend=Manifold -o "$tmp/plate.stl" "$here/src/parts/top_shell.scad" || exit 1
for h in 0 0.1 0.5; do
    cat > "$tmp/shifted.scad" <<SCAD
use <$here/src/parts/vit_switches.scad>
translate([0, $h * sin(15), -$h * cos(15)]) vit_switches();
SCAD
    openscad -q --backend=Manifold -o "$tmp/switch.stl" "$tmp/shifted.scad" || exit 1
    if out=$("$SCAD_CHECK_BIN" check-collisions "$tmp/plate.stl" "$tmp/switch.stl" 2>&1); then rc=0; else rc=$?; fi
    [ "$rc" -eq 3 ] || { echo "tilted contact at sink $h: expected collision report, got $rc" >&2; echo "$out" >&2; exit 1; }
    depth=$(printf '%s\n' "$out" | sed -n 's/.*penetration depth \([0-9.]*\) mm.*/\1/p' | head -1)
    [ -n "$depth" ] || { echo "collision report omitted its measured penetration depth" >&2; echo "$out" >&2; exit 1; }
    case $h in
        0) awk -v value="$depth" 'BEGIN { exit !(value <= 0.05) }' || { echo "contact depth not near zero: $depth" >&2; echo "$out" >&2; exit 1; } ;;
        0.1) awk -v value="$depth" 'BEGIN { d=value-0.1; if(d<0)d=-d; exit !(d<=0.02) }' || { echo "0.1 mm sink was not measured accurately: $depth" >&2; echo "$out" >&2; exit 1; } ;;
        0.5) awk -v value="$depth" 'BEGIN { d=value-0.5; if(d<0)d=-d; exit !(d<=0.05) }' || { echo "0.5 mm sink was not measured accurately: $depth" >&2; echo "$out" >&2; exit 1; } ;;
    esac
done
