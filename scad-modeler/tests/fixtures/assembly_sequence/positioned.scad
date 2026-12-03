case = is_undef(CASE) ? "open" : CASE;
part = is_undef(PART) ? "housing" : PART;
module box(lo, hi) { translate(lo) cube(hi - lo); }
module hollow(top_z) {
    difference() {
        box([0,0,0], [30,30,20]);
        box([5,5,5], [25,25, top_z]);
    }
}
if (part == "housing") {
    if (case == "open") hollow(21);
    else if (case == "thinwall") hollow(19.6);
    else hollow(15);
} else if (case == "press" && part == "block") {
    difference() { box([0,0,0], [30,30,15]); box([10,10,5], [20,20,16]); }
} else if (case == "press" && part == "pin") {
    box([9.8,9.8,6], [20.2,20.2,14]);
} else if (case == "sealed_overlap" && part == "pin") {
    box([12,12,6], [18,18,15.2]);
} else if (case == "thinwall" && part == "pins") {
    box([10,10,10], [11,11,11]);
    box([19,19,18], [20,20,19]);
} else if (case == "slide" && part == "plate_a") {
    box([0,0,0], [20,20,5]);
} else if (case == "slide" && part == "plate_b") {
    box([0,0,5], [20,20,10]);
} else if (case == "open" && part == "block") {
    box([10,10,5], [20,20,12]);
} else if (case == "open" && part == "lid") {
    box([0,0,20], [30,30,23]);
} else if (case == "closed" && part == "pin") {
    box([12,12,6], [18,18,14]);
}
