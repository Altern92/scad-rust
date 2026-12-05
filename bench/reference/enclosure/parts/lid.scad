include <../params.scad>
// NO_RETENTION: benchmark enclosure; the lid screws are outside what this reference checks
// EXPECTED_BBOX: [68, 48, 3.5]
// EXPECTED_THROUGH_HOLES: 0
module lid() {
    translate([0, 0, lip_h]) cube([outer_l, outer_w, lid_t]);
    translate([wall + lip_gap, wall + lip_gap, 0]) difference() {
        cube([inner_l - 2 * lip_gap, inner_w - 2 * lip_gap, lip_h + 0.01]);
        translate([lip_wall, lip_wall, -1]) cube([inner_l - 2 * lip_gap - 2 * lip_wall, inner_w - 2 * lip_gap - 2 * lip_wall, lip_h + 2]);
    }
}
lid();
