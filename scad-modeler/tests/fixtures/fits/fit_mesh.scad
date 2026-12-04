kind = is_undef(KIND) ? "fit" : KIND;
part = is_undef(PART) ? "peg" : PART;
peg_d = is_undef(PEG_D) ? 10 : PEG_D;
hole_d = is_undef(HOLE_D) ? 10.2 : HOLE_D;
gap = is_undef(GAP) ? 0.2 : GAP;
solid = is_undef(SOLID) ? 0 : SOLID;
if (kind == "near") {
    if (part == "blk_a") translate([-5,-5,0]) cube([10,10,5]);
    else translate([-5,-5,5+gap]) cube([10,10,5]);
} else if (part == "peg") {
    translate([0,0,0]) cylinder(d=peg_d, h=20, $fn=192);
} else if (solid) {
    translate([0,0,0]) cylinder(d=hole_d, h=10, $fn=192);
} else {
    difference() {
        translate([-15,-15,5]) cube([30,30,10]);
        translate([0,0,4]) cylinder(d=hole_d, h=12, $fn=192);
    }
}
