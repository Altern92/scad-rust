// Standalone BOSL2 fixture. Changing D1 to 10 removes the required taper.
// PROPORTION: w_x@0.9 / x = 0.46 +- 0.06
include <BOSL2/std.scad>
include <../references/organic-patterns.scad>
D1 = 4;
limb([[0,0,0], [0,0,6], [0,0,14], [0,0,20]], 10, D1);
