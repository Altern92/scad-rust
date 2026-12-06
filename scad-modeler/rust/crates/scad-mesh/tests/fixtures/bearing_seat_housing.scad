module part_housing() { difference() { translate([-20,-20,0]) cube([40,40,12]); translate([0,0,12-7]) cylinder(d=22.02,h=8,$fn=160); translate([0,0,-1]) cylinder(d=12,h=14,$fn=120); } }
part_housing();
