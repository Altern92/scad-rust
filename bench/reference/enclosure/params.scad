// Electronics enclosure: base with standoffs, a 60 x 40 board, a lid with a locating lip.
$fn = 48;
pcb_l = 60; pcb_w = 40; pcb_t = 1.6;
pcb_hole_d = 3.2; pcb_hole_inset = 3.5;   // M3 holes 3.5 mm in from each board corner
part_l = 20; part_w = 15; part_h = 10;    // tallest component (a connector), centred on the board
wall = 2; floor_t = 2; side_gap = 2;      // board-to-wall gap on every side
standoff_h = 5; standoff_d = 6; pilot_d = 2.5; pilot_depth = 4;
inner_l = pcb_l + 2 * side_gap; inner_w = pcb_w + 2 * side_gap;
outer_l = inner_l + 2 * wall; outer_w = inner_w + 2 * wall;
base_h = 22;                              // outer height of the base, lid sits on top
lid_t = 2; lip_h = 1.5; lip_wall = 1.2; lip_gap = 0.2;
board_z = floor_t + standoff_h;           // underside of the board
// Board hole centres in base coordinates
hole_xy = [for (x = [pcb_hole_inset, pcb_l - pcb_hole_inset], y = [pcb_hole_inset, pcb_w - pcb_hole_inset])
           [wall + side_gap + x, wall + side_gap + y]];
assert(board_z + pcb_t + part_h < base_h, "tallest component reaches the lid");
