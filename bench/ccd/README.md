# CCD sampling miss measurements

`miss_cases.tsv` contains 135 measured rotation runs and 15 measured linear runs of the current `motion-sweep`. Each rotation run moves a rectangular radial blade about the origin past a cylindrical post centered at radius `R`. Both parts have thickness `w` (0.2, 1, or 3 mm). `R` is 10, 50, or 200 mm. The tested steps are 1, 2 (the default), and 4 degrees, with five deterministic start phases per cell. The linear controls translate matching 0.2 mm cubes toward each other at 1 mm per degree-parameter. The generator and replay test live in `scad-modeler/rust/crates/scad-checks/src/motion_sweep/tests.rs`; set `CCD_WRITE_TABLE=1` when running `generate_ccd_miss_table_from_motion_sweep_runs` to regenerate the TSV. The generator writes `detected` only from a real `motion-sweep` result.

For the rotating blade and round post, first contact is set by the blade half-width plus the post radius, which is `w`. The exact angular interval is `2 asin(w/R)` (in radians, converted to degrees in the TSV). The blade extends beyond the post center, so its end does not limit contact. The speed at the contact point is `Vmax = R*pi/180` mm per degree for a one-degree-per-degree revolute driver. For the linear controls, the exact contact interval is `2w/Vmax` in the degree-parameter, since the two 0.2 mm cubes meet over a combined width of `2w`.

For the rotation grid, the heuristic predicts a miss when `w < Vmax * step`. It is only a phase-independent warning rule: it predicts 85 of the 135 rotation runs, and conservative advancement detects all 135. That leaves 85 heuristic false positives and no false negatives. For the linear controls, the corresponding collision width is `2w`; all 15 satisfy that comparison, and conservative advancement detects all 15, leaving 15 heuristic false positives and no false negatives. Overall, the table has 100 predicted misses and zero observed misses: 100 heuristic false positives and no false negatives. The heuristic inequality alone does not account for conservative advancement. The previously missed rotation cases at `R=200 mm`, `w=0.2 mm`, with 2- and 4-degree steps, and the 4-degree linear control are now detected.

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
