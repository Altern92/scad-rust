depth = is_undef(DEPTH) ? 7 : DEPTH;
part = is_undef(PART) ? "housing" : PART;
if (part == "housing") {
    difference() {
        translate([0,0,6]) cube([40,40,12], center=true);
        translate([0,0,12-depth]) cylinder(d=22, h=depth+1, $fn=128);
        translate([0,0,-1]) cylinder(d=15, h=14, $fn=128);
    }
} else {
    translate([0,0,12-depth+3.5]) cylinder(d=21.98, h=7, $fn=128);
}
