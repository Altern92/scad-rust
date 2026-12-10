# NIST Algorithm Testing System least-squares reference pairs

Source: [NIST L2 Reference Pairs](https://www.nist.gov/document/nist-l2-reference-pairszip), downloaded 2026-12-09.
The NIST work is public domain. The `.ds` and `.fit` files are preserved byte for byte from the supplied archive.

## File format

Each `.ds` file is plain text (some files use CRLF line endings): the first number is the point count, followed by
that many rows of three whitespace-separated Cartesian coordinates `x y z`. This applies to every folder, including
`Line2d` and `Circle2d`; the folder name identifies the ATS problem family, not the number of columns.

Each `.fit` file is plain text with one numeric parameter per line. The conventions below were checked against all
240 pairs:

- Line2d, Line3d: point, unit direction. Plane: point, unit normal. The point is the data centroid projected onto the
  fitted line or plane.
- Circle2d: center, normal `[1, 0, 0]` (the 2D data lie in a plane of constant `x`), diameter.
- Circle3d: center, unit normal, diameter. NIST fits the least-squares plane first and then the least-squares circle of
  the points projected into that plane; a free 3D orthogonal-distance circle fit differs from the reference by up to
  6e-4 in center position.
- Sphere: center, diameter.
- Cylinder: axis point (centroid projected onto the axis), unit axis direction, diameter.
- Cone: eight numbers. Axis point `P` (centroid projected onto the axis), unit direction `d` pointing toward the
  opening (radius grows along `+d`), `s1` = orthogonal distance from `P` to the cone surface (the radius at `P` is
  `s1 / cos(half_angle)`), and `s2` = full apex angle in degrees.

The fit API reports radii instead of diameters and, for cones, the radius at the axis point and the half-angle in
radians; the comparison converts the reference accordingly.

Points on a line or axis are not unique, so the comparison checks geometry rather than coordinates: direction angle
(sign-insensitive except the cone opening direction), distance from the reference point to the fitted line, axis or
plane, center distance for circles and spheres, normal angle for Circle3d, and size.

## Tolerances and measured deviations

Every one of the 240 pairs is compared; none is skipped. Lengths must agree within 1e-9 of the data bounding-box
diagonal and angles (directions and the cone half-angle) within 1e-9 rad for every geometry. Measured worst
deviations of the fit against the references (2026-12-10):

| Geometry | Sets | Worst length / extent | Worst angle (rad) |
| --- | --- | --- | --- |
| Line2d | 30 | 2.9e-13 | 2.6e-15 |
| Line3d | 30 | 9.0e-14 | 1.1e-14 |
| Plane | 30 | 1.9e-14 | 1.6e-13 |
| Circle2d | 30 | 5.6e-14 | n/a |
| Circle3d | 30 | 1.2e-12 | 5.1e-14 |
| Sphere | 30 | 4.1e-12 | n/a |
| Cylinder | 30 | 4.4e-13 | 2.7e-11 |
| Cone | 30 | 2.6e-11 | 4.3e-12 |

These are comparison thresholds for algorithm behaviour, not claimed instrument accuracy.
