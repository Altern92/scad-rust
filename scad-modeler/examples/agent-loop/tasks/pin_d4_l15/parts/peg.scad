// NO_BBOX: minimal fit example checks the mating fit only
// NO_THROUGH_HOLES_CHECK: minimal fit example checks the mating fit only
// NO_RETENTION: cylindrical test pin is retained by the declared fit
include <../params.scad>
module peg() { cylinder(d=4, h=15, $fn=128); }
peg();
