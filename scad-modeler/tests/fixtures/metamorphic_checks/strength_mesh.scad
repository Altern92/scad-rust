name = is_undef(NAME) ? "bar_x6" : NAME;
module bore(d, depth, x=0, y=0, top=15) {
    translate([x,y,top-depth]) cylinder(d=d, h=depth+0.02, $fn=96);
}
module block() { translate([-10,-10,0]) cube([20,20,15]); }
module insert_block(d, depth, x=0) {
    difference() { block(); bore(d, depth, x); }
}
if (name == "blk_good") insert_block(4.2, 6.7);
else if (name == "blk_knurl") insert_block(4.6, 6.7);
else if (name == "blk_shallow") insert_block(4.2, 5.9);
else if (name == "blk_wall") insert_block(4.2, 6.7, 6.9);
else if (name == "blk_step") {
    difference() { block(); bore(6.0,2.4); bore(4.2,6.71); }
} else if (name == "blk_slit") {
    difference() {
        block();
        bore(4.2,6.71);
        rotate([0,0,15]) translate([0,-6,8.3]) cube([0.8,12,15], center=true);
    }
} else if (name == "bar_x6") translate([0,-3,-3]) cube([50,6,6]);
else if (name == "bar_x3") translate([0,-1.5,-1.5]) cube([50,3,3]);
else if (name == "bar_z6") translate([-3,-3,0]) cube([6,6,50]);
else if (name == "bar_gap") difference() {
    translate([0,-3,-3]) cube([50,6,6]);
    translate([23,-4,-4]) cube([4,8,8]);
}
