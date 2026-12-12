// NO_BBOX: minimal example; only the fit is checked
// NO_THROUGH_HOLES_CHECK: minimal example; only the fit is checked
// NO_RETENTION: minimal example; only the fit is checked
include <../params.scad>
module hole() { difference() { cylinder(d=14, h=10, $fn=128); translate([0,0,-1]) cylinder(d=10+2*fit_gap, h=12, $fn=128); } }
hole();
