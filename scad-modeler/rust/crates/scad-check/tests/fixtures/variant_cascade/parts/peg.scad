// NO_BBOX: cascade fixture; only the fit, the collision and the hole are checked
// NO_THROUGH_HOLES_CHECK: cascade fixture; only the fit, the collision and the hole are checked
// NO_RETENTION: cascade fixture; only the fit, the collision and the hole are checked
include <../params.scad>
module peg(shift) { translate([shift, 0, 0]) cylinder(d=10, h=10, $fn=128); }
peg(peg_shift);
