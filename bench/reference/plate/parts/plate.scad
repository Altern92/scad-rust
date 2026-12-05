include <../params.scad>
// NO_RETENTION: single loose plate; fastening is what the holes are for
// EXPECTED_BBOX: [80, 60, 4]
// EXPECTED_THROUGH_HOLES: 11
// EXPECTED_HOLE: [40, 30, 2, "Z", 12.0]
// EXPECTED_HOLE: [50.607, 40.607, 2, "Z", 4.5]
// EXPECTED_HOLE: [29.393, 40.607, 2, "Z", 4.5]
// EXPECTED_HOLE: [29.393, 19.393, 2, "Z", 4.5]
// EXPECTED_HOLE: [50.607, 19.393, 2, "Z", 4.5]
// SENSITIVE_TO: plate_t
module slot() hull() for (dx = [-1, 1]) translate([dx * (slot_len - slot_w) / 2, 0, 0]) cylinder(d = slot_w, h = plate_t + 2);
module plate() {
    difference() {
        cube([plate_l, plate_w, plate_t]);
        for (x = [corner_inset, plate_l - corner_inset], y = [corner_inset, plate_w - corner_inset])
            translate([x, y, -1]) cylinder(d = corner_d, h = plate_t + 2);
        translate([plate_l / 2, plate_w / 2, -1]) cylinder(d = bore_d, h = plate_t + 2);
        for (i = [0 : bolt_n - 1])
            translate([plate_l / 2 + bolt_pcd / 2 * cos(45 + 360 * i / bolt_n), plate_w / 2 + bolt_pcd / 2 * sin(45 + 360 * i / bolt_n), -1])
                cylinder(d = bolt_d, h = plate_t + 2);
        for (x = [slot_x, plate_l - slot_x]) translate([x, plate_w / 2, -1]) slot();
    }
}
plate();
