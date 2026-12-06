// NO_RETENTION: benchmark fixture; only the fit is under test
// NO_BBOX: benchmark fixture; only the fit is under test
// NO_THROUGH_HOLES_CHECK: benchmark fixture; only the fit is under test
include <../params.scad>
module hole() { difference() { cylinder(d=9, h=10, center=true, $fn=128); cylinder(d=5+2*printed_tolerance, h=12, center=true, $fn=128); } }
hole();
