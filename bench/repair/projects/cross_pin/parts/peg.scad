// NO_RETENTION: benchmark fixture; only the fit is under test
// NO_BBOX: benchmark fixture; only the fit is under test
// NO_THROUGH_HOLES_CHECK: benchmark fixture; only the fit is under test
include <../params.scad>
module peg() { rotate([0,90,0]) cylinder(d=8, h=10, center=true, $fn=128); }
peg();
