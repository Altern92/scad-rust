#!/usr/bin/env python3
"""Reference values for bench/reference, computed from the dimensions only (no scad-check, no OpenSCAD).

Prints one line per value: case, key, value. run.sh holds the same numbers as its expected values;
README.md shows the formulas. Standard library only.
"""
from math import cos, sin, tan, radians, pi, hypot, ceil, sqrt


def across_flats(d, n):
    """Across-flats width of a regular n-gon inscribed in a circle of diameter d (OpenSCAD cylinder)."""
    return d * cos(pi / n)


def fragments(r, fn=0, fa=12.0, fs=2.0):
    """OpenSCAD get_fragments_from_r."""
    if fn > 0:
        return max(fn, 3)
    return int(ceil(max(min(360.0 / fa, r * 2 * pi / fs), 5)))


def inv(a):
    return tan(a) - a


def ring(radial, r, hole_r, outer_r):
    """Solid samples of the attachment ring: 6 points in each of the XY, XZ, YZ planes at radius r
    around a point `radial` mm from a vertical standoff axis (point on +X of the axis). A sample is
    solid when its distance from the axis lies in [hole_r, outer_r] (z stays inside the standoff)."""
    solid = 0
    for k in range(6):
        c, s = cos(2 * pi * k / 6), sin(2 * pi * k / 6)
        for dx, dy in ((r * c, r * s), (r * c, 0.0), (0.0, r * c)):  # XY, XZ, YZ planes
            d = hypot(radial + dx, dy)
            solid += hole_r <= d <= outer_r
    return solid


out = []

# --- plate (80 x 60 x 4, $fn = 64) ---
off = 30 / 2 * cos(radians(45))
out += [("plate/*", "bolt_xy_offset", off),                       # 15 cos 45 = 10.607
        ("plate/ok", "bbox_z", 4.0),
        ("plate/ok", "holes", 4 + 1 + 4 + 2),                   # corner + bore + bolt circle + slots
        ("plate/ok", "bore_af", across_flats(12, 64)),
        ("plate/ok", "corner_ligament", 6 - 3.4 / 2)]
lig = 80 - 79 - 3.4 / 2                                          # hole at x = 79 on an 80 mm plate
out += [("plate/corner_hole_breaks_edge", "corner_ligament", lig),
        ("plate/corner_hole_breaks_edge", "holes", 11 - 2 * (lig < 0))]  # both x = 79 holes open
out += [("plate/bolt_circle_wrong_pcd", "bolt_offset", (30 - 28) / 2),
        ("plate/plate_too_thin", "bbox_z", 3.0)]


assert fragments(2.5, fa=2, fs=0.3) == 53 and ring(5, 0.75, 0, 10) == 18 and ring(5, 0.75, 9, 10) == 0  # self-check
for case, key, value in out:
    print(f"{case:34s} {key:24s} {value:.4f}")
