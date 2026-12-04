// Metal standard parts (P56, 2026-11-29): ISO 4762 / 4032 / 7089 fasteners, 60xx / 62xx deep groove ball
// bearings, DIN 6885-1 keys and keyways, IPE beams, EN 10219 rectangular hollow sections. Same rules as
// purchased_parts.scad: every number comes from the source named in its family's table, a designation the
// table does not hold is an OpenSCAD assert (never a nearest size or a default), and round parts are
// circumscribed envelopes (env_cyl). Threads, chamfers and seals are not modelled: these are outer bounds
// for collision / fit checks, not drawings. Each table is [name, source, fields, rows]; -D 'PART="_dump"'
// echoes them all for the fixture's provenance check (tests/fixtures/metal_parts_lib).
use <purchased_parts.scad>

ISO4762 = ["ISO 4762 hexagon socket head cap screw",
  "fasten.it/norms/norm/din_en_iso_4762 (DIN EN ISO 4762:2004 table reproduced by permission of DIN), read 2026-11-29; dk = dk max plain, k = k max, s = s nom, t = t min. Cross-check: engineersedge.com/iso_socket_head_screw.htm (M3 dk 5.5 k 3, M8 dk 13 k 8)",
  ["size", "d", "dk", "k", "s", "t"],
  [["M3", 3, 5.5, 3, 2.5, 1.3], ["M4", 4, 7, 4, 3, 2], ["M5", 5, 8.5, 5, 4, 2.5], ["M6", 6, 10, 6, 5, 3],
   ["M8", 8, 13, 8, 6, 4], ["M10", 10, 16, 10, 8, 5], ["M12", 12, 18, 12, 10, 6]]];

ISO4032 = ["ISO 4032 hexagon regular nut (style 1)",
  "engineersedge.com/hardware/bs_en_iso_4032_hexagon_nuts__14571.htm (BS EN ISO 4032:2001 Table 1), read 2026-11-29; m = m max, s = s nom. Cross-check: torqbolt.com/iso-4032-hexagon-nuts-dimensions-standards-specifications (M6 m 5.2 s 10, M8 m 6.8 s 13) and fasten.it DIN EN ISO 4032:2013 (agrees except M6 m 5, a typo: its m min 4.7 would leave a 0.3 band only from 5.0)",
  ["size", "d", "m", "s"],
  [["M3", 3, 2.4, 5.5], ["M4", 4, 3.2, 7], ["M5", 5, 4.7, 8], ["M6", 6, 5.2, 10], ["M8", 8, 6.8, 13],
   ["M10", 10, 8.4, 16], ["M12", 12, 10.8, 18]]];

ISO7089 = ["ISO 7089 plain washer, normal series, grade A",
  "fasten.it/norms/norm/din_en_iso_7089 (DIN EN ISO 7089:2000), read 2026-11-29; d1 = hole nom (min), d2 = outside nom (max), h = thickness nom. Cross-check: westfieldfasteners.co.uk/Standards/Washer_ISO7089_M.html Table 1 (M3 3.2/7/0.5, M12 13/24/2.5)",
  ["size", "d1", "d2", "h"],
  [["M3", 3.2, 7, 0.5], ["M4", 4.3, 9, 0.8], ["M5", 5.3, 10, 1], ["M6", 6.4, 12, 1.6], ["M8", 8.4, 16, 1.6],
   ["M10", 10.5, 20, 2], ["M12", 13, 24, 2.5]]];

BEARINGS = ["Deep groove ball bearing, 60xx / 62xx boundary dimensions",
  "NSK product pages oss.nsk.com/<designation>-dgbb-sr.html (6000-6010, 6200-6210), read 2026-11-29; r = r min chamfer. Cross-check: Schaeffler FAG 6204-C-2Z datasheet (uk.misumi-ec.com/pdf/ds/FAG1/FAG1_F4033240654_EN.pdf: 20/47/14, r 1) and NTN-SNR 6200 datasheet (docs.rs-online.com/ff65/A700000015131227.pdf: 10/30/9, r 0.6)",
  ["designation", "d", "D", "B", "r"],
  [["6000", 10, 26, 8, 0.3], ["6001", 12, 28, 8, 0.3], ["6002", 15, 32, 9, 0.3], ["6003", 17, 35, 10, 0.3],
   ["6004", 20, 42, 12, 0.6], ["6005", 25, 47, 12, 0.6], ["6006", 30, 55, 13, 1], ["6007", 35, 62, 14, 1],
   ["6008", 40, 68, 15, 1], ["6009", 45, 75, 16, 1], ["6010", 50, 80, 16, 1],
   ["6200", 10, 30, 9, 0.6], ["6201", 12, 32, 10, 0.6], ["6202", 15, 35, 11, 0.6], ["6203", 17, 40, 12, 0.6],
   ["6204", 20, 47, 14, 1], ["6205", 25, 52, 15, 1], ["6206", 30, 62, 16, 1], ["6207", 35, 72, 17, 1.1],
   ["6208", 40, 80, 18, 1.1], ["6209", 45, 85, 19, 1.1], ["6210", 50, 90, 20, 1.1]]];

DIN6885 = ["DIN 6885-1 parallel key and keyway (shaft d over lo up to hi)",
  "fasten.it/norms/norm/din_6885-1 (DIN 6885-1:1968 table, withdrawn edition; current 2021-11 not read), read 2026-11-29; t1 = shaft keyway depth, t2 = hub keyway depth. Cross-check: engineersedge.com/hardware/parallel_key_and_taper_keys_dimensions_15236.htm (12-17: 5x5 t1 3 t2 2.3; 22-30: 8x7 t1 4 t2 3.3)",
  ["shaft", "lo", "hi", "b", "h", "t1", "t2"],
  [["6-8", 6, 8, 2, 2, 1.2, 1], ["8-10", 8, 10, 3, 3, 1.8, 1.4], ["10-12", 10, 12, 4, 4, 2.5, 1.8],
   ["12-17", 12, 17, 5, 5, 3, 2.3], ["17-22", 17, 22, 6, 6, 3.5, 2.8], ["22-30", 22, 30, 8, 7, 4, 3.3],
   ["30-38", 30, 38, 10, 8, 5, 3.3], ["38-44", 38, 44, 12, 8, 5, 3.3], ["44-50", 44, 50, 14, 9, 5.5, 3.8],
   ["50-58", 50, 58, 16, 10, 6, 4.3], ["58-65", 58, 65, 18, 11, 7, 4.4], ["65-75", 65, 75, 20, 12, 7.5, 4.9],
   ["75-85", 75, 85, 22, 14, 9, 5.4]]];

IPE = ["IPE European I-beam (EN 10365)",
  "British Steel IPE datasheet, britishsteel.co.uk/wp-content/uploads/2026/07/IPE-datasheet-21.07.26.pdf, read 2026-11-29 (IPE 80 not listed there; IPE 330+ radii disagree with other tables, so not taken). Cross-check: h b tw tf from wermac.org/steel/dim_ipe_inp.html and blog.projectmaterials.com IPE table (IPE 100 100/55/4.1/5.7, IPE 200 200/100/5.6/8.5); r single-source, consistent with the datasheet's d = h - 2 tf - 2 r",
  ["designation", "h", "b", "tw", "tf", "r"],
  [["IPE100", 100, 55, 4.1, 5.7, 7], ["IPE120", 120, 64, 4.4, 6.3, 7], ["IPE140", 140, 73, 4.7, 6.9, 7],
   ["IPE160", 160, 82, 5, 7.4, 9], ["IPE180", 180, 91, 5.3, 8, 9], ["IPE200", 200, 100, 5.6, 8.5, 12],
   ["IPE220", 220, 110, 5.9, 9.2, 12], ["IPE240", 240, 120, 6.2, 9.8, 15], ["IPE270", 270, 135, 6.6, 10.2, 15],
   ["IPE300", 300, 150, 7.1, 10.7, 15]]];

// EN 10219-2 Table 3 external corner radius ro, as multiples of T: [T up to, ro min, ro max]. The size itself is
// the designation (H x B x T), so rhs() takes numbers; ro has no nominal value in the standard, only this band.
RHS_RO = ["EN 10219-2 cold formed hollow section, external corner profile",
  "newsteelconstruction.com/wp/wp-content/uploads/digi/NSCTechnicalDigest2018/page_6.html Table 1 (from EN 10219-2), read 2026-11-29. Cross-check: Tata Steel SHS235 page (products.tatasteelnederland.com/product-ranges/tubes/structural-tubes/shs235, EN10219 Part 2 Table 3: T<=6 1.6T-2.4T, 6<T<=10 2.0T-3.0T)",
  ["band", "t_max", "ro_min_x", "ro_max_x"],
  [["T<=6", 6, 1.6, 2.4], ["T<=10", 10, 2.0, 3.0], ["T>10", 1e9, 2.4, 3.6]]];

METAL_FAMILIES = [ISO4762, ISO4032, ISO7089, BEARINGS, DIN6885, IPE, RHS_RO];

// One row by designation; anything else stops the render with the list of known designations.
function metal_row(fam, key) = let(r = [for (x = fam[3]) if (x[0] == key) x])
    assert(len(r) == 1, str(fam[0], ": unknown designation \"", key, "\"; known: ", [for (x = fam[3]) x[0]])) r[0];

// DIN 6885-1 row for shaft diameter d (over lo, up to and including hi).
function din6885(d) = let(r = [for (x = DIN6885[3]) if (is_num(d) && d > x[1] && d <= x[2]) x])
    assert(len(r) == 1, str("din6885: shaft d = ", d, " outside the table (over 6 up to 85 mm)")) r[0];

function _need(v, what) = assert(is_num(v) && v > 0, str(what, " is required (no default)")) v;

// Screw axis on Z: head on top of z = 0, shank down to z = -L. L is the nominal length (under the head).
module iso4762_bolt(size, L) {
    p = metal_row(ISO4762, size); l = _need(L, "iso4762_bolt: length L");
    difference() { env_cyl(p[2], p[3]); translate([0, 0, p[3] - p[5]]) cylinder(d = p[4] / cos(30), h = p[5] + 1, $fn = 6); }
    translate([0, 0, -l]) env_cyl(p[1], l);
}
module iso4032_nut(size) { p = metal_row(ISO4032, size);
    difference() { cylinder(d = p[3] / cos(30), h = p[2], $fn = 6); translate([0, 0, -1]) cylinder(d = p[1], h = p[2] + 2, $fn = 48); } }
module iso7089_washer(size) { p = metal_row(ISO7089, size);
    difference() { env_cyl(p[2], p[3]); translate([0, 0, -1]) cylinder(d = p[1], h = p[3] + 2, $fn = 48); } }
module bearing(designation) { p = metal_row(BEARINGS, designation);
    difference() { env_cyl(p[2], p[3]); translate([0, 0, -1]) cylinder(d = p[1], h = p[3] + 2, $fn = 48); } }

// Key (form B, square ends: an outer bound of form A) lying along Z, bottom at y = 0, width on X.
module din6885_key(d, l) { k = din6885(d); translate([-k[3] / 2, 0, 0]) cube([k[3], k[4], _need(l, "din6885_key: length l")]); }
// Shaft along Z with a keyway t1 deep on +Y, key_l long, centred on the length.
module din6885_shaft(d, length, key_l) { k = din6885(d); L = _need(length, "din6885_shaft: length"); kl = _need(key_l, "din6885_shaft: key_l");
    assert(kl <= L, "din6885_shaft: key_l longer than the shaft");
    difference() { env_cyl(d, L); translate([-k[3] / 2, d / 2 - k[5], (L - kl) / 2]) cube([k[3], k[5] + 1, kl]); } }
// Cutter for the hub keyway: subtract from a hub bored to d (bore axis Z), reaches t2 past the bore on +Y.
module din6885_hub_cut(d, l) { k = din6885(d); translate([-k[3] / 2, 0, 0]) cube([k[3], d / 2 + k[6], _need(l, "din6885_hub_cut: length l")]); }

// I-beam along Z: web on Y (height h), flanges on X (width b), root radius r at the web-flange corners.
module ipe(designation, L) { p = metal_row(IPE, designation); r = p[5];
    linear_extrude(_need(L, "ipe: length L")) offset(r = -r) offset(delta = r) union() {
        for (s = [-1, 1]) translate([-p[2] / 2, s > 0 ? p[1] / 2 - p[4] : -p[1] / 2]) square([p[2], p[4]]);
        translate([-p[3] / 2, -p[1] / 2]) square([p[3], p[1]]);
    } }

// Rectangular / square hollow section h x b x t along Z. ro (external corner radius) has no nominal value in
// EN 10219-2, only the Table 3 band: measure or ask the supplier and pass it. Inner corner = ro - t (concentric;
// the standard leaves the internal profile unspecified).
module rhs(h, b, t, ro, L) {
    T = _need(t, "rhs: wall t"); R = _need(ro, "rhs: external corner radius ro (EN 10219-2 gives only a band)");
    band = [for (x = RHS_RO[3]) if (T <= x[1]) x][0];
    assert(R >= band[2] * T - 1e-9 && R <= band[3] * T + 1e-9, str("rhs: ro = ", R, " outside EN 10219-2 Table 3 band ",
           band[2] * T, "..", band[3] * T, " mm for t = ", T));
    assert(_need(h, "rhs: h") > 2 * R && _need(b, "rhs: b") > 2 * R, "rhs: h and b must exceed 2 ro");
    module rr(x, y, rad) offset(r = rad, $fn = 48) square([x - 2 * rad, y - 2 * rad], center = true);
    linear_extrude(_need(L, "rhs: length L")) difference() { rr(b, h, R); rr(b - 2 * T, h - 2 * T, R - T); }
}

PART = is_undef(PART) ? "" : PART;   // -D PART=... renders one for the fixture
if (PART == "_dump") for (f = METAL_FAMILIES) echo(f);
if (PART == "bolt") iso4762_bolt(S, is_undef(L) ? undef : L);
if (PART == "nut") iso4032_nut(S);
if (PART == "washer") iso7089_washer(S);
if (PART == "bearing") bearing(S);
if (PART == "key") din6885_key(D, is_undef(L) ? undef : L);
if (PART == "shaft") din6885_shaft(D, 40, 20);
if (PART == "hub_cut") din6885_hub_cut(D, 10);
if (PART == "ipe") ipe(S, 100);
if (PART == "rhs") rhs(40, 40, 3, RO, 50);
