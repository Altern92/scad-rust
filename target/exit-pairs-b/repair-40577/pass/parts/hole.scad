include <../params.scad>
module part_hole() { difference() { cylinder(d=12,h=10,$fn=128); translate([0,0,-1]) cylinder(d=10+gap,h=12,$fn=128); } }
