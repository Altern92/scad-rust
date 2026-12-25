#!/bin/sh
# P80 drain/vent check must not PASS on voxel tolerance or on thin cavities.
# Defects: 2.8 mm vent FAILs for sla; 3.4 mm vent is within voxel resolution of 3.5 mm, so
# sla reports it as not checked (exit 2) and fdm WARNs; a 3 mm and a 1.5 mm thick flat
# cavity behind a 0.8 mm pinhole FAIL for sla/sls (WARN for fdm).
# Controls: a 5 mm vent and an open 3 mm groove pass.
# FDM cases set a fitting bed so their WARN-only drain check is accompanied by a judged bed comparison.
# STL sources (openscad --backend=Manifold):
#   vent_<d>mm:          $fn=48; difference(){cube(30,center=true); cube(20,center=true); cylinder(d=<d>,h=40);}
#   flat_3mm_pinhole:    $fn=32; difference(){cube([30,30,10],center=true); cube([24,24,3],center=true); cylinder(d=0.8,h=20);}
#   plate_1_5mm_pinhole: $fn=32; difference(){cube([30,30,3],center=true); cube([24,24,1.5],center=true); cylinder(d=0.8,h=20);}
#   groove_3mm_open:     difference(){cube([30,30,10],center=true); translate([0,0,5]) cube([3,20,10],center=true);}
set -u
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-scad-check}
out=
run_case() {
    stl=$1 process=$2 expected=$3 pattern=$4
    bed_args=
    if [ "$process" = fdm ]; then
        bed_args='--bed 100 100 100'
    fi
    # shellcheck disable=SC2086
    out=$("$SCAD_CHECK_BIN" check-printability --stl "$here/$stl.stl" --process "$process" --overhang-deg 90 --wall-samples 1 --min-wall 0 $bed_args 2>&1)
    rc=$?
    if [ "$rc" -ne "$expected" ] || ! printf '%s\n' "$out" | grep -q -- "$pattern"; then
        echo "FAIL printability_drain_resolution: $stl/$process expected exit $expected with '$pattern', got $rc" >&2
        echo "$out" >&2
        exit 1
    fi
}
run_case vent_2_8mm sla 3 'without a path for a 3.5 mm drain'
run_case vent_3_4mm sla 2 'UNDECIDED DRAIN.*within voxel resolution of 3.5 mm'
run_case vent_3_4mm fdm 0 'WARN: UNDECIDED DRAIN'
run_case flat_3mm_pinhole sla 3 'without a path for a 3.5 mm drain'
run_case flat_3mm_pinhole fdm 0 'WARN: TRAPPED VOLUME'
run_case plate_1_5mm_pinhole sls 3 'without a path for a 3.5 mm drain'
run_case vent_5mm sla 0 '^OK:'
run_case groove_3mm_open sla 0 '^OK:'
run_case groove_3mm_open fdm 0 '^OK:'
echo 'printability_drain_resolution: sub-3.5 mm vents and thin pinhole cavities flagged; 5 mm vent and open 3 mm groove pass'
