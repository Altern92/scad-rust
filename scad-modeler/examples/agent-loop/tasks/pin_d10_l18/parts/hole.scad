// NO_BBOX: minimal fit example checks the mating fit only
// NO_THROUGH_HOLES_CHECK: minimal fit example checks the mating fit only
// NO_RETENTION: minimal fit example checks the mating fit only
include <../params.scad>
module hole() { difference() { cylinder(d=14, h=18, $fn=128); translate([0,0,-1]) cylinder(d=10+2*fit_gap, h=18+2, $fn=128); } }
hole();
