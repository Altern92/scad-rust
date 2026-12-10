# NIST Algorithm Testing System least-squares reference pairs

Source: [NIST L2 Reference Pairs](https://www.nist.gov/document/nist-l2-reference-pairszip), downloaded 2026-12-09.
The NIST work is public domain. The `.ds` and `.fit` files are preserved byte for byte from the supplied archive.

## File format

Each `.ds` file is plain text: first line is the number of sample points, followed by that many rows of
whitespace-separated Cartesian coordinates (2 columns for `Line2d`/`Circle2d`; 3 for all other sets).
Each `.fit` file is plain text with one numeric parameter per line. Parameter order is point then direction for
lines, point then normal for planes, center then radius for circles/spheres, axis point then direction then radius
for cylinders, and apex then axis direction then half-angle in radians for cones. The supplied directions use
unit vectors; fit comparison normalizes direction sign (opposite directions are equivalent). The cone reference
uses its listed apex and axis convention.

The archive does not state numerical tolerances. Tests use the task-specified 1e-9 relative tolerance for positions
and radii and 1e-9 rad for direction comparisons. These are comparison thresholds, not claimed instrument accuracy.
