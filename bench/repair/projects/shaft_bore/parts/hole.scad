include <../params.scad>
module hole() { difference() { cylinder(d=14, h=10, $fn=128); translate([0,0,-1]) cylinder(d=10+2*printed_tolerance, h=12, $fn=128); } }
hole();
