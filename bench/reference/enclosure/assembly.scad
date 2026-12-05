include <params.scad>
use <parts/base.scad>
use <parts/board.scad>
use <parts/lid.scad>
MODE = is_undef(MODE) ? "assembly" : MODE;
PART = is_undef(PART) ? "" : PART;
BOARD_AT = [wall + side_gap, wall + side_gap, board_z];
LID_Z = base_h - lip_h;
module place(n) {
    if (n == "base") base();
    else if (n == "board") translate(BOARD_AT) board();
    else if (n == "lid") translate([0, 0, LID_Z]) lid();
    else assert(false, str("unknown part ", n));
}
if (MODE == "assembly") { place("base"); place("board"); place("lid"); }
else if (MODE == "part") place(PART);
