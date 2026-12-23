include <parts/hole.scad>
include <parts/peg.scad>
MODE = is_undef(MODE) ? "assembly" : MODE;
PART = is_undef(PART) ? "" : PART;
if (MODE == "part") { if (PART == "hole") part_hole(); else if (PART == "peg") part_peg(); } else { part_hole(); part_peg(); }
