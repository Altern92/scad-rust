#!/usr/bin/env python3
"""Metal part strength, analytic: fatigue, bolted joints, welds (P53 / P54 / P55, 2026-11-29).

No mesh: every number comes from <project>/metal_loads.json {"cases": [{"type": ..., "name": ...}]}.
Material values (Sut, Sy, E, Sf, Se) come from the case, taken from the user's datasheet: nothing is
defaulted, a missing value is a usage error (exit 4). Units N, mm, MPa. Source: Shigley's Mechanical
Engineering Design, 10th ed. (Budynas & Nisbett), chapters cited per formula.

"fatigue" (Shigley ch. 6): {"material": "steel" | "aluminium", "Sut_mpa", "Sy_mpa", "surface", "loading":
  "bending" | "axial" | "torsion", "d_mm" (bending/torsion: the diameter, or the equivalent diameter de of
  Table 6-3 for a non-rotating or non-round section), "reliability" (50 | 90 | 95 | 99 | 99.9 | 99.99),
  "kd" (temperature factor, default 1 = room temperature), "kt" and "q" (q needed when kt > 1),
  "sigma_a_mpa", "sigma_m_mpa", optional "tau_a_mpa", "tau_m_mpa" with "kts" (and "qs" when kts > 1),
  "criterion": "goodman" | "gerber" | "asme", "safety"}; aluminium also "cycles" and "Sf_mpa".
  Se' = 0.5 Sut (Sut <= 1400 MPa) else 700 MPa (Eq. 6-8), steel only. Aluminium has no endurance limit:
  Se' = the datasheet fatigue strength Sf at the stated cycle count (never assumed); steel may give the same.
  Marin Se = ka kb kc kd ke Se' (Eq. 6-18); ka = a Sut^b (Eq. 6-19, Table 6-2 a/b in MPa);
  kb = 1.24 d^-0.107 (2.79..51 mm), 1.51 d^-0.157 (51..254 mm), 1 for axial (Eq. 6-20);
  kc = 1 bending, 0.85 axial, 0.59 torsion (Eq. 6-26; use "bending" when sigma and tau are combined, 6-14);
  ke from Table 6-5. Notch: Kf = 1 + q (Kt - 1) (Eq. 6-32), Kt and q read by the user off Peterson's
  charts / Shigley Fig. 6-20, 6-21, A-15 (charts cannot be read here). Kf multiplies alternating and mean.
  Combined: sigma' = sqrt((Kf sigma)^2 + 3 (Kfs tau)^2) for the alternating and the mean part (Eq. 6-66).
  Goodman 1/n = sa/Se + sm/Sut (Eq. 6-41); Gerber n = 1/2 (Sut/sm)^2 (sa/Se) [-1 + sqrt(1 + (2 sm Se /
  (Sut sa))^2)] (Table 6-7); ASME-elliptic n = 1 / sqrt((sa/Se)^2 + (sm/Sy)^2) (Table 6-8); first-cycle
  yield (Langer) n = Sy / (sa + sm). A compressive mean counts as zero (sm < 0: n = Se/sa). FAIL when the
  chosen criterion or yield n < safety.
"bolted_joint" (Shigley ch. 8; VDI 2230 covers the same quantities in more detail): {"d_mm", "pitch_mm"
  (metric coarse/fine), "property_class" ("8.8", "9.8", "10.9", "12.9", or "Sp_mpa" + "Sut_mpa" given),
  "Se_mpa" (fully corrected bolt endurance strength, Shigley Table 8-17 or the bolt maker: required, no
  table here), "grip_mm", "threaded_in_grip_mm", "bolt_E_mpa", "member_E_mpa", "preload": "reusable" |
  "permanent" or "preload_N", "load_N" (external tension per bolt, max), "load_min_N" (default 0), "safety"}.
  At = pi/4 (d - 0.9382 p)^2 (ISO 898-1 stress area); kb = Ad At E / (Ad lt + At ld) (Eq. 8-17);
  km = 0.5774 pi E d / (2 ln(5 (0.5774 l + 0.5 d) / (0.5774 l + 2.5 d))) (Eq. 8-22: one member material,
  30 deg frustum, washer face 1.5 d); C = kb / (kb + km) (Eq. 8-24); Fp = At Sp, Fi = 0.75 Fp reusable,
  0.90 Fp permanent (Eq. 8-31); separation n0 = Fi / (P (1 - C)) (Eq. 8-29); load factor
  nL = (Sp At - Fi) / (C P) (Eq. 8-28); proof np = Sp At / (C P + Fi) (Eq. 8-30, FAIL < 1);
  fatigue Goodman with preload: sa = C (Pmax - Pmin) / (2 At), sm = C (Pmax + Pmin) / (2 At) + Fi/At,
  si = Fi/At, nf = Se (Sut - si) / (Sut sa + Se (sm - si)) (Eq. 8-38). n0, nL, nf FAIL < safety.
  Property classes (Sp, Sut, size range) read 2026-11-29 on https://www.ux.uis.no/~hirpa/6KdB/ME/metric_bolt_strength.htm
  ("Mechanical Requirements for Carbon Steel Externally-Threaded Metric Fasteners", = Shigley Table 8-11);
  the ranges are the intersection with Shigley's (8.8 M16-M36, 10.9 M5-M20). Outside the range: usage error.
"weld" (Shigley ch. 9): {"joint": "fillet" | "butt", "h_mm" (fillet leg / butt plate thickness), "lines":
  [[[x1, y1], [x2, y2]], ...] (weld lines in the weld plane), "force_N": [Fx, Fy, Fz] (Fx, Fy in the plane,
  Fz normal to it) acting at "at": [x, y], "allow_mpa" or "electrode": "E70" (AWS: FEXX = the number in ksi,
  allowed shear on the throat 0.30 FEXX, Shigley Table 9-4 / AWS D1.1, quoted in AISC FRR 2024-02 Eq. 2.1)}.
  Throat t = 0.707 h (fillet) or h (complete-penetration butt). Line group treated as lines (Table 9-1/9-2):
  A = t sum L, J = t sum (L^3/12 + L rc^2), centroid of the lines. Primary shear F/A; secondary shear from
  the torsion T = r x F about the centroid: T r / J at right angles to r (Eq. 9-4); out-of-plane force:
  Fz/A plus the bending part Fz a^T S^-1 p (S = throat second-moment matrix of the group, a = load offset,
  p = point offset: the linear stress that balances Fz and its moment), all added as vectors on the throat
  (Shigley's convention) and taken at the line ends, where a linear field peaks. FAIL when |tau| > allow.
NOT modelled: finite-life S-N for steel (infinite life only unless Sf given), Miner damage, notch-root
yielding, multi-material member frusta or gaskets, embedment/preload loss, thread stripping (check_fasteners.py),
weld base-metal and HAZ checks, weld fatigue, directional strength increase (AWS 1 + 0.5 sin^1.5).

Usage: python3 check_metal_strength.py --project-dir . [--loads metal_loads.json]
Exit: 0 pass, 2 nothing to check, 3 fail, 4 usage.
"""
import argparse
import json
import math
import os
import sys

EXIT_OK, EXIT_NONE, EXIT_FAIL, EXIT_USAGE = 0, 2, 3, 4
SURFACE = {"ground": (1.58, -0.085), "machined": (4.51, -0.265), "cold-drawn": (4.51, -0.265),
           "hot-rolled": (57.7, -0.718), "as-forged": (272.0, -0.995)}            # Shigley Table 6-2, MPa
KC = {"bending": 1.0, "axial": 0.85, "torsion": 0.59}                             # Eq. 6-26
KE = {50: 1.0, 90: 0.897, 95: 0.868, 99: 0.814, 99.9: 0.753, 99.99: 0.702}        # Table 6-5
BOLT = {"8.8": (600, 830, 16, 36), "9.8": (650, 900, 1.6, 16), "10.9": (830, 1040, 5, 20),
        "12.9": (970, 1220, 1.6, 36)}                                              # Sp, Sut, d min, d max
KSI = 6.894757


def usage(msg):
    print(f"ERROR: {msg}", file=sys.stderr)
    sys.exit(EXIT_USAGE)


def num(c, k, pos=True):
    if k not in c:
        usage(f"case {c.get('name', '?')}: missing {k} (no default: take it from the datasheet)")
    v = float(c[k])
    if pos and v <= 0:
        usage(f"case {c.get('name', '?')}: {k} must be > 0")
    return v


def pick(c, k, table):
    if c.get(k) not in table:
        usage(f"case {c.get('name', '?')}: {k} {c.get(k)!r} (one of {', '.join(map(str, table))})")
    return table[c[k]]


def kf(c, kt_key, q_key):
    kt = num(c, kt_key)
    return 1.0 if kt == 1 else 1 + num(c, q_key) * (kt - 1)


def fatigue(c):
    mat, sut, sy, sf = c.get("material"), num(c, "Sut_mpa"), num(c, "Sy_mpa"), num(c, "safety")
    if mat not in ("steel", "aluminium"):
        usage(f"case {c.get('name')}: material {mat!r} (steel or aluminium)")
    if mat == "aluminium" or "Sf_mpa" in c:   # aluminium has no endurance limit: the datasheet Sf at N cycles
        se0, src = num(c, "Sf_mpa"), f"Sf {float(c['Sf_mpa']):g} at {num(c, 'cycles'):g} cycles"
    else:
        se0 = 0.5 * sut if sut <= 1400 else 700.0
        src = f"Se' {se0:.1f}"
    a, b = pick(c, "surface", SURFACE)
    ka = a * sut ** b
    load = c.get("loading")
    kc = pick(c, "loading", KC)
    if load == "axial":
        kb = 1.0
    else:
        d = num(c, "d_mm")
        if not 2.79 <= d <= 254:
            usage(f"case {c.get('name')}: d_mm {d:g} outside the size-factor range 2.79..254 mm")
        kb = 1.24 * d ** -0.107 if d <= 51 else 1.51 * d ** -0.157
    kd, ke = float(c.get("kd", 1.0)), pick(c, "reliability", KE)
    se = ka * kb * kc * kd * ke * se0
    k = kf(c, "kt", "q")
    ta, tm = float(c.get("tau_a_mpa", 0)), float(c.get("tau_m_mpa", 0))
    ks = kf(c, "kts", "qs") if ta or tm else 1.0
    sa = math.hypot(k * num(c, "sigma_a_mpa", False), math.sqrt(3) * ks * ta)
    sm = math.copysign(math.hypot(k * num(c, "sigma_m_mpa", False), math.sqrt(3) * ks * tm), float(c["sigma_m_mpa"]) or 1)
    if sa <= 0:
        usage(f"case {c.get('name')}: no alternating stress (sigma_a_mpa / tau_a_mpa): not a fatigue case")
    s = max(sm, 0.0)
    goodman = 1 / (sa / se + s / sut)
    gerber = 0.5 * (sut / s) ** 2 * (sa / se) * (-1 + math.sqrt(1 + (2 * s * se / (sut * sa)) ** 2)) if s else se / sa
    asme = 1 / math.hypot(sa / se, s / sy)
    ny = sy / (sa + abs(sm))
    crit = c.get("criterion")
    n = {"goodman": goodman, "gerber": gerber, "asme": asme}.get(crit) or usage(
        f"case {c.get('name')}: criterion {crit!r} (goodman, gerber or asme)")
    out = []
    if n < sf:
        out.append(f"n {crit} {n:.2f} < safety {sf:g} -- Hint: larger section or radius (lower Kt), better surface "
                   "finish, or lower the alternating load")
    if ny < sf:
        out.append(f"n yield {ny:.2f} < safety {sf:g} (first cycle yields) -- Hint: larger section or a stronger material")
    head = (f"fatigue {c.get('name')} ({mat}, {crit}): Se {se:.1f} MPa ({src}, ka {ka:.3f}, kb {kb:.3g}, kc {kc:g}, "
            f"kd {kd:g}, ke {ke:g}), Kf {k:.3f}, sigma_a {sa:.1f}, sigma_m {sm:.1f} MPa; n goodman {goodman:.2f}, "
            f"gerber {gerber:.2f}, asme {asme:.2f}, yield {ny:.2f} (safety {sf:g})")
    return head, out


def bolted(c):
    d, p, sf = num(c, "d_mm"), num(c, "pitch_mm"), num(c, "safety")
    cls = c.get("property_class")
    if cls is not None:
        sp, sut, dlo, dhi = pick(c, "property_class", BOLT)
        if not dlo <= d <= dhi:
            usage(f"case {c.get('name')}: class {cls} is tabulated for M{dlo:g}-M{dhi:g} only, not M{d:g}: give Sp_mpa and Sut_mpa")
    else:
        sp, sut = num(c, "Sp_mpa"), num(c, "Sut_mpa")
    se, l, lt = num(c, "Se_mpa"), num(c, "grip_mm"), num(c, "threaded_in_grip_mm", False)
    eb, em, P, pmin = num(c, "bolt_E_mpa"), num(c, "member_E_mpa"), num(c, "load_N"), float(c.get("load_min_N", 0))
    if lt > l:
        usage(f"case {c.get('name')}: threaded_in_grip_mm {lt:g} > grip_mm {l:g}")
    at, ad = math.pi / 4 * (d - 0.9382 * p) ** 2, math.pi / 4 * d * d
    kb = ad * at * eb / (ad * lt + at * (l - lt))
    km = 0.5774 * math.pi * em * d / (2 * math.log(5 * (0.5774 * l + 0.5 * d) / (0.5774 * l + 2.5 * d)))
    C = kb / (kb + km)
    fp = at * sp
    if "preload_N" in c:
        fi, how = num(c, "preload_N"), "given"
    else:
        fac = pick(c, "preload", {"reusable": 0.75, "permanent": 0.90})
        fi, how = fac * fp, f"{fac:g} Fp"
    n0 = fi / (P * (1 - C))
    nl = (fp - fi) / (C * P)
    npf = fp / (C * P + fi)
    sa = C * (P - pmin) / (2 * at)
    si = fi / at
    sm = C * (P + pmin) / (2 * at) + si
    nf = se * (sut - si) / (sut * sa + se * (sm - si))
    out = []
    if n0 < sf:
        out.append(f"separation n0 {n0:.2f} < safety {sf:g} -- Hint: more preload, a stiffer bolt pattern (more or larger bolts)")
    if nl < sf:
        out.append(f"load factor nL {nl:.2f} < safety {sf:g} -- Hint: a larger bolt or a higher property class")
    if npf < 1:
        out.append(f"proof np {npf:.2f} < 1: the bolt passes its proof load -- Hint: lower the preload or use a larger bolt")
    if nf < sf:
        out.append(f"fatigue nf {nf:.2f} < safety {sf:g} -- Hint: a longer, slimmer bolt (lower C), more bolts, or rolled threads after heat treatment")
    head = (f"bolted_joint {c.get('name')}: M{d:g}x{p:g} {cls or 'given Sp/Sut'}, At {at:.2f} mm2, kb {kb / 1000:.1f} kN/mm, "
            f"km {km / 1000:.1f} kN/mm, C {C:.3f}, Fi {fi:.0f} N ({how}); n0 {n0:.2f}, nL {nl:.2f}, np {npf:.2f}, "
            f"nf {nf:.2f} (safety {sf:g})")
    return head, out


def weld(c):
    joint, h = c.get("joint"), num(c, "h_mm")
    t = {"fillet": 0.707 * h, "butt": h}.get(joint) or usage(f"case {c.get('name')}: joint {joint!r} (fillet or butt)")
    if "allow_mpa" in c:
        allow = num(c, "allow_mpa")
    elif str(c.get("electrode", "")).upper().startswith("E") and str(c["electrode"])[1:].isdigit():
        allow = 0.30 * float(str(c["electrode"])[1:]) * KSI
    else:
        usage(f"case {c.get('name')}: give allow_mpa or electrode (e.g. \"E70\")")
    segs = c.get("lines") or usage(f"case {c.get('name')}: no lines")
    fx, fy, fz = (float(v) for v in c["force_N"])
    ax_, ay_ = (float(v) for v in c["at"])
    L = [math.dist(*s) for s in segs]
    if min(L) <= 0:
        usage(f"case {c.get('name')}: a weld line has zero length")
    Lsum = sum(L)
    xc = sum(l * (s[0][0] + s[1][0]) / 2 for l, s in zip(L, segs)) / Lsum
    yc = sum(l * (s[0][1] + s[1][1]) / 2 for l, s in zip(L, segs)) / Lsum
    sxx = syy = sxy = 0.0          # unit second moments of the lines about the centroid (int x^2, y^2, xy dL)
    for l, ((x1, y1), (x2, y2)) in zip(L, segs):
        mx, my, dx, dy = (x1 + x2) / 2 - xc, (y1 + y2) / 2 - yc, x2 - x1, y2 - y1
        sxx += l * (mx * mx + dx * dx / 12)
        syy += l * (my * my + dy * dy / 12)
        sxy += l * (mx * my + dx * dy / 12)
    A, J = t * Lsum, t * (sxx + syy)
    T = (ax_ - xc) * fy - (ay_ - yc) * fx
    det = sxx * syy - sxy * sxy
    worst = 0.0
    for s in segs:
        for x, y in s:
            rx, ry = x - xc, y - yc
            vx, vy = fx / A - T * ry / J, fy / A + T * rx / J
            a1, a2 = ax_ - xc, ay_ - yc     # sigma = Fz/A + Fz a^T S^-1 p, S = t [[sxx, sxy], [sxy, syy]]
            vz = fz / A + (fz * (a1 * (syy * rx - sxy * ry) + a2 * (sxx * ry - sxy * rx)) / (t * det) if det > 1e-12 and fz else 0.0)
            worst = max(worst, math.sqrt(vx * vx + vy * vy + vz * vz))
    out = [f"tau {worst:.1f} MPa > allow {allow:.1f} on the throat -- Hint: a larger leg h, longer welds, or move the welds "
           "further apart (larger J)"] if worst > allow else []
    head = (f"weld {c.get('name')} ({joint}, throat {t:.3f} mm): A {A:.1f} mm2, J {J:.0f} mm4, tau {worst:.1f} MPa "
            f"(allow {allow:.1f})")
    return head, out


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--project-dir", default=".")
    ap.add_argument("--loads", default="metal_loads.json")
    a = ap.parse_args()
    p = os.path.join(a.project_dir, a.loads)
    if not os.path.isfile(p):
        print("SKIP metal: no metal_loads.json (no fatigue, bolted joint or weld case declared)")
        return EXIT_NONE
    try:
        cases = json.load(open(p)).get("cases", [])
    except (ValueError, AttributeError) as e:
        usage(f"{p}: {e}")
    if not cases:
        print("SKIP metal: metal_loads.json declares no cases")
        return EXIT_NONE
    fails = 0
    for c in cases:
        fn = {"fatigue": fatigue, "bolted_joint": bolted, "weld": weld}.get(c.get("type"))
        if fn is None:
            usage(f"case {c.get('name', '?')}: type {c.get('type')!r} (fatigue, bolted_joint or weld)")
        try:
            head, out = fn(c)
        except (KeyError, TypeError, ValueError, ZeroDivisionError) as e:
            usage(f"case {c.get('name', '?')}: bad or missing field ({e})")
        print(f"{'FAIL' if out else 'OK  '} {head}")
        for o in out:
            print(f"       {o}")
        fails += bool(out)
    print(f"METAL: {len(cases)} case(s), {fails} failure(s)")
    return EXIT_FAIL if fails else EXIT_OK


if __name__ == "__main__":
    sys.exit(main())
