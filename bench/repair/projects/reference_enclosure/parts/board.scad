include <../params.scad>
// NO_RETENTION: purchased board, held by the standoff screws
// EXPECTED_BBOX: [60, 40, 11.6]
// EXPECTED_THROUGH_HOLES: 4
// EXPECTED_HOLE: [3.5, 3.5, 0.8, "Z", 3.2]
module board() {
    difference() {
        cube([pcb_l, pcb_w, pcb_t]);
        for (x = [pcb_hole_inset, pcb_l - pcb_hole_inset], y = [pcb_hole_inset, pcb_w - pcb_hole_inset])
            translate([x, y, -1]) cylinder(d = pcb_hole_d, h = pcb_t + 2);
    }
    translate([(pcb_l - part_l) / 2, (pcb_w - part_w) / 2, pcb_t]) cube([part_l, part_w, part_h]);
}
board();
