include <params.scad>
use <parts/peg.scad>
use <parts/hole.scad>
MODE = is_undef(MODE) ? "assembly" : MODE;
PART = is_undef(PART) ? "" : PART;
if (MODE == "part") { if (PART == "peg") peg(peg_shift); else if (PART == "hole") hole(fit_gap, oval); }
else { peg(peg_shift); hole(fit_gap, oval); }
