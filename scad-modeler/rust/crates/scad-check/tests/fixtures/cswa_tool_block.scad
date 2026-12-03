// Reference model for the CSWA sample "Tool Block" (P37), re-modelled from the published drawing by the
// maintainer's agent; no drawing content is reproduced here. It proves the bench scoring, it is not a task answer
// key for agents (they get bench/tasks.json prompts only). STEP 1-2: extruded profile; 3: step, slot, Ø11 hole;
// 4: 1 mm-wall pocket. Profile origin: left edge x=0, lowest face y=0; extrusion along z from 0 to C.
A = 81; B = 57; C = 43; STEP = 1;
$fn = 256;

function arc(c, r, a0, a1, n = 128) = [for (i = [0:n]) c + r * [cos(a0 + (a1 - a0) * i / n), sin(a0 + (a1 - a0) * i / n)]];

// top: 10 deg line from (14, 51) tangent to an R19 arc that ends at the top flat's left corner (A-29, B)
P0 = [14, 51]; d = [cos(10), -sin(10)]; nn = [sin(10), cos(10)]; Q = [A - 29, B];
w = P0 + 19 * nn - Q; wd = w * d; s = -wd - sqrt(wd * wd - w * w + 361);
C19 = P0 + s * d + 19 * nn; T = P0 + s * d;
// bottom: R29 centre on the diagonal (A-29,0)-(A,B-24) at height 19; R5 fillet tangent to y=19 and to R29
cx = A - 29 + 19 * 29 / (B - 24); xl = cx - sqrt(29 * 29 - 19 * 19);
x5 = cx - sqrt(34 * 34 - 25); at = atan2(5, cx - x5);
prof = concat([[0, 44], [7, 51], [14, 51]],
              arc(C19, 19, atan2(T[1] - C19[1], T[0] - C19[0]), atan2(Q[1] - C19[1], Q[0] - C19[0])),
              [[A - 5, B], [A, B - 5], [A, B - 24], [A - 29, 0]],
              arc([cx, 19], 29, 180 + asin(19 / 29), 180 + at), arc([x5, 14], 5, at, 90), [[7, 19], [0, 26]]);
// step 3 slot boundary: R41 centred on the right edge's line, crossing the diagonal 36 below the top
Pd = [A - 29 + (B - 36) * 29 / (B - 24), B - 36]; ys = Pd[1] + sqrt(41 * 41 - (A - Pd[0]) ^ 2);

module zone() intersection() { polygon(prof); translate([A - 52, 19]) square([100, 100]); }   // full-depth zone

difference() {
  linear_extrude(C) polygon(prof);
  translate([14, 33, -1]) cylinder(d = 14, h = C + 2);
  if (STEP >= 3) {
    translate([A - 14, B - 14, -1]) cylinder(d = 11, h = C + 2);
    translate([0, 0, -1]) linear_extrude(20) difference() { polygon(prof); zone(); }
    translate([0, 0, 8]) linear_extrude(24) intersection() { polygon(prof); translate([A, ys]) circle(41); }
  }
  if (STEP >= 4) difference() {   // pocket from the stepped face, floor 12 below the top, 1 mm walls (also round the slot)
    translate([0, 0, -1]) linear_extrude(33) offset(delta = -1) zone();
    translate([A, ys, 7]) cylinder(r = 42, h = 26);
  }
}
