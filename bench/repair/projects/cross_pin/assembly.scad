use <parts/peg.scad>
use <parts/hole.scad>
MODE = is_undef(MODE) ? "assembly" : MODE;
PART = is_undef(PART) ? "" : PART;
if (MODE == "part") { if (PART == "peg") peg(); else if (PART == "hole") hole(); }
else { peg(); hole(); }
