# CCD sampling miss measurements

`miss_cases.tsv` contains 135 measured rotation runs, 15 measured linear runs, and 20 measured coupled-rotation runs of the current `motion-sweep`. The first 150 retain the single-driver controls: each rotation run moves a rectangular radial blade about the origin past a cylindrical post centered at radius `R`; the linear controls translate matching 0.2 mm cubes toward each other. The coupled rows rotate two cubes at the same time, one around the Z axis and the other around the X axis, with distinct rigid drivers. The generator and replay test live in `scad-modeler/rust/crates/scad-checks/src/motion_sweep/tests.rs`; set `CCD_WRITE_TABLE=1` when running `generate_ccd_miss_table_from_motion_sweep_runs` to regenerate the TSV. The generator writes `detected` only from a real `motion-sweep` result.

For the rotating blade and round post, first contact is set by the blade half-width plus the post radius, which is `w`. The exact angular interval is `2 asin(w/R)` (in radians, converted to degrees in the TSV). The blade extends beyond the post center, so its end does not limit contact. The speed at the contact point is `Vmax = R*pi/180` mm per degree for a one-degree-per-degree revolute driver. For the linear controls, the exact contact interval is `2w/Vmax` in the degree-parameter, since the two 0.2 mm cubes meet over a combined width of `2w`.

The legacy single-driver rows contain 150 detections and zero misses. The coupled-motion section contains 20 detections and zero misses. The composed slide+spin section adds 10 detections and zero misses. Overall, 180 of 180 measured contact cases were detected, with zero observed misses. The legacy heuristic predicted 100 misses, all false positives after conservative advancement; the coupled and composed rows exercise summed speed bounds for multiple driven members and multiple drivers on one member. These finite fixtures do not prove other motion geometries.

Each cell below shows predicted misses / observed misses among its five phases.

| R (mm) | w (mm) | 1 deg | 2 deg | 4 deg |
|---:|---:|---:|---:|---:|
| 10 | 0.2 | 0/0 | 5/0 | 5/0 |
| 10 | 1 | 0/0 | 0/0 | 0/0 |
| 10 | 3 | 0/0 | 0/0 | 0/0 |
| 50 | 0.2 | 5/0 | 5/0 | 5/0 |
| 50 | 1 | 0/0 | 5/0 | 5/0 |
| 50 | 3 | 0/0 | 0/0 | 5/0 |
| 200 | 0.2 | 5/0 | 5/0 | 5/0 |
| 200 | 1 | 5/0 | 5/0 | 5/0 |
| 200 | 3 | 5/0 | 5/0 | 5/0 |

These measurements confirm the generator fixtures and the checker behavior for this finite set of motions; they do not prove other motion geometries.
