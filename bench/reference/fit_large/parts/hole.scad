// NO_BBOX: minimal example; only the fit is checked
// NO_THROUGH_HOLES_CHECK: minimal example; only the fit is checked
// NO_RETENTION: minimal example; only the fit is checked
include <../params.scad>
module hole() { difference() { cylinder(d=24, h=20, $fn=64); translate([0,0,-1]) cylinder(d=20+2*fit_gap, h=22, $fn=64); } }
hole();
