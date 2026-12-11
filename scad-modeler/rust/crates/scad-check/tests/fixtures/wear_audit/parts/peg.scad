// NO_BBOX: minimal example; only the fit is checked
// NO_THROUGH_HOLES_CHECK: minimal example; only the fit is checked
// NO_RETENTION: minimal example; only the fit is checked
include <../params.scad>
module peg() { cylinder(d=10, h=10, $fn=128); }
peg();
