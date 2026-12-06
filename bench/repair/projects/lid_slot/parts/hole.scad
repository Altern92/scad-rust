include <../params.scad>
// Round locating boss with a shallow radial key slot, checked at the cylindrical seating face.
module hole() { difference() { cylinder(d=14, h=10, $fn=128); translate([0,0,-1]) cylinder(d=10+2*lid_slot_gap, h=12, $fn=128); translate([-0.5,-8,7]) cube([1,16,4]); } }
hole();
