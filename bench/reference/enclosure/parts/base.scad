include <../params.scad>
// NO_RETENTION: benchmark enclosure; the lid screws are outside what this reference checks
// EXPECTED_BBOX: [68, 48, 22]
// EXPECTED_THROUGH_HOLES: 0
// SENSITIVE_TO: wall
module base() {
    difference() {
        cube([outer_l, outer_w, base_h]);
        translate([wall, wall, floor_t]) cube([inner_l, inner_w, base_h]);
    }
    for (p = hole_xy) translate([p[0], p[1], floor_t - 0.01]) difference() {
        cylinder(d = standoff_d, h = standoff_h + 0.01);
        translate([0, 0, standoff_h + 0.01 - pilot_depth]) cylinder(d = pilot_d, h = pilot_depth + 1);
    }
}
base();
