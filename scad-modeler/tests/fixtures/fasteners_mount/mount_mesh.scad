part = is_undef(PART) ? "plate" : PART;
reliefs = is_undef(RELIEFS) ? 0 : RELIEFS;
holes = is_undef(HOLES) ? 0 : HOLES;
extra = is_undef(EXTRA) ? 0 : EXTRA;
module bore(d, x, y, z0, z1) { translate([x,y,z0]) cylinder(d=d, h=z1-z0, $fn=48); }
if (part == "plate") {
    difference() {
        cube([60,40,10]);
        bore(3.3,15,10,-1,11); bore(3.3,15,30,-1,11);
        bore(4.2,45,10,-1,11); bore(4.2,45,30,-1,11);
        if (extra) bore(5,30,20,-1,11);
    }
} else {
    difference() {
        translate([0,0,10]) cube([60,40,10]);
        if (reliefs) { bore(10,15,10,9,16); bore(10,15,30,9,16); }
        if (holes) { bore(5.5,45,10,9,21); bore(5.5,45,30,9,21); }
    }
}
