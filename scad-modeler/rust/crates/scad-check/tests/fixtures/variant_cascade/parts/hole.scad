// NO_BBOX: cascade fixture; only the fit, the collision and the hole are checked
// NO_THROUGH_HOLES_CHECK: cascade fixture; only the fit, the collision and the hole are checked
// NO_RETENTION: cascade fixture; only the fit, the collision and the hole are checked
include <../params.scad>
module hole(gap, stretch) { difference() { cylinder(d=14, h=10, $fn=128); translate([0,0,-1]) scale([stretch, 1, 1]) cylinder(d=10+2*gap, h=12, $fn=128); } }
hole(fit_gap, oval);
