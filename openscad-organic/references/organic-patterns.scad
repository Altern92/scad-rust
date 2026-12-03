// RAG-passport: file=references/organic-patterns.scad | skill=openscad-organic | applies_to=[hull-chain, skin, sweep, detail-on-surface, snap-fit] | units=mm | printer=FDM | version=2026-09-11 | source=06_RAG_taisykles (T2). 1 pattern = 1 retrievable chunk.
// organic-patterns.scad — copy-paste templates.
// BOSL2 required for skin/sweep/bezier: add 'include <BOSL2/std.scad>' in YOUR file,
// or place these templates in a file that already includes it.
// Sources: makerblock jack, BOSL2 skin tutorial, adeptus-dad plating, review 2026-09-09.

// CHUNK: pattern=hull_chain | applies_to=[limb, tentacle, tail] | depends_on=none
// Pattern 0: piecewise hull chain (limb / tentacle / tail backbone).
// pts = list of [x,y,z] joints; r = ball radius at each joint.
module hull_chain(pts, r) {
    // NOTE: plain translate() here — do NOT 'use <BOSL2/std.scad>' in THIS file
    // (BOSL2 overrides translate and breaks pts[i] indexing). Include BOSL2
    // in your own file alongside this one instead.
    for (i = [0 : len(pts)-2])
        hull() {
            translate(pts[i]) sphere(r = r, $fn = 24);
            translate(pts[i+1]) sphere(r = r, $fn = 24);
        }
}

// CHUNK: pattern=skinned_body | applies_to=[body, torso, skin] | depends_on=none
// Pattern 1: skinned body from circular profiles.
// sections = [[z, diameter], ...] bottom to top; n = points per circle.
function circle_prof(z, d, n=24) = [for (i = [0 : n-1]) [d/2*cos(i*360/n), d/2*sin(i*360/n), z]];
module body(sections) {
    skin([for (s = sections) circle_prof(s[0], s[1])],
         slices = 8, refine = 1, method = "distance", caps = true);
}
// Usage: body([[0, 20], [10, 24], [20, 18], [30, 8]]);  // torso->neck

// CHUNK: pattern=swept_limb | applies_to=[limb, arm, leg, horn, tail] | depends_on=none
// Pattern 2: swept limb along bezier (arm / leg / horn / tail).
// path_pts = 4 bezier controls; d0/d1 = start/end diameter.
module limb(path_pts, d0, d1, N = 32) {
    assert(d0 > 0 && d1 > 0, "limb diameters must be positive");
    path = bezier_curve(path_pts, splinesteps = N);
    path_sweep(circle(d = d0, $fn = 24), path, scale = d1/d0);
}

// CHUNK: pattern=detail_on_surface | applies_to=[eye, rivet, scale, detail] | depends_on=hull_chain
// Pattern 3: detail blob ON surface (eye / rivet / scale).
// pos = [x,y,z] on surface; r = blob radius; sink 30% into surface.
module detail_on(pos, r) {
    translate(pos) sphere(r = r, $fn = 20);
}

// CHUNK: pattern=snap_base | applies_to=[base, minibase, snap-fit] | depends_on=none
// Pattern 4: round base and optional split peg for a mating socket.
// d = base diameter, h = height.
module base_round(d = 30, h = 4) {
    cylinder(d1 = d, d2 = d - 2, h = h, $fn = 64);
}


// Split peg with a tapered snap bead. Size the mating socket and test it in the chosen material.
module snap_base(d = 30, h = 4, peg_d = 6, peg_h = 6, slot = 1.2, bead = 0.35) {
    assert(d > peg_d + 2 * bead + 2 && h > 0 && peg_h > 2);
    assert(peg_d > slot && slot > 0 && bead > 0);
    union() {
        base_round(d, h);
        translate([0, 0, h-0.01])
            difference() {
                union() {
                    cylinder(d = peg_d, h = peg_h + 0.01, $fn = 64);
                    translate([0, 0, peg_h-1])
                        cylinder(d1 = peg_d + 2*bead, d2 = peg_d, h = 1, $fn = 64);
                }
                translate([-slot/2, -peg_d, 0.01])
                    cube([slot, 2*peg_d, peg_h + 1]);
            }
    }
}
