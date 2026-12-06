// 40x30x8 plate, 20x10 pocket 3 mm deep, corner radius 2 mm (faceted, $fn=32).
difference() {
    translate([-20,-15,0]) cube([40,30,8]);
    translate([0,0,5]) linear_extrude(4) offset(r=2, $fn=32) square([16,6], center=true);
}
