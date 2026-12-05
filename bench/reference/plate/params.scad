// Parametric mounting plate: corner holes, a bolt circle around a centre bore, two adjustment slots.
$fn = 64;
plate_l = 80; plate_w = 60; plate_t = 4;
corner_d = 3.4; corner_inset = 6;        // M3 clearance holes, centre 6 mm from each edge
bore_d = 12;                             // centre bore at (plate_l/2, plate_w/2)
bolt_d = 4.5; bolt_pcd = 30; bolt_n = 4; // M4 clearance on a 30 mm pitch circle, first hole at 45 deg
slot_w = 4; slot_len = 10; slot_x = 12;  // slot centre 12 mm in from each short edge, along X
assert(corner_inset > corner_d / 2, "corner hole breaks out of the edge");
