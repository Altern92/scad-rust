// NO_RETENTION: benchmark fixture; only the fit is under test
// NO_BBOX: benchmark fixture; only the fit is under test
// NO_THROUGH_HOLES_CHECK: benchmark fixture; only the fit is under test
include <../params.scad>
module hole() { rotate([0,90,0]) difference() { cylinder(d=12, h=10, center=true, $fn=128); cylinder(d=8+2*pin_gap, h=12, center=true, $fn=128); } }
hole();
