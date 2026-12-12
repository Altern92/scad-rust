# Deterministic reference coverage

This folder records the provenance and intent of the Rust parity fixtures. The
fixtures themselves live beside the Rust tests. Existing pinned peer contracts
are recorded under `scad-modeler/contract/upstream/`.

The upstream reference is commit `3fa5f1f6f010a9949786707249f591432f7f4062`
of `openscad-cad-skills` (local read-only clone used for this port). The native
CLI contract is pinned to package version 0.2.0. CI runs the locked Rust
workspace tests, builds the release CLI, and runs the shell fixture suite with
`SCAD_CHECK_BIN`. Geometry checks use OpenSCAD 2026.06.04 and Manifold.

The CSWA Tool Block test uses the upstream `bench/cswa/tool_block.scad` model
from the pinned commit, derived from the published practice exam. It renders
Q3–Q6 and checks 939.54 g, 1032.32 g, 628.18 g, and 432.58 g at 7.9 g/cm³ with
the published benchmark's ±1% tolerance. The wrong-hole control changes Ø14 to
Ø16 and must fail even though it keeps the declared reference mass.

The gear fixture uses the same OpenSCAD and BOSL2 versions on Linux and
Windows. It checks the reference centre distance, motion clearance, and source
paths in the signed receipt. These are deterministic geometry tests. The
separate P37 agent evaluation and the P68 experiment require generated models
from controlled agent sessions.

Run the deterministic Rust checks from the repository root:

```sh
cargo test --workspace --locked --manifest-path scad-modeler/rust/Cargo.toml
SCAD_CHECK_BIN="$PWD/scad-modeler/rust/target/release/scad-check" bash scad-modeler/tests/run_all.sh
```

## Reference projects

Five reference projects, each with a correct version and deliberately broken variants. Every
variant changes one line of the correct project (`run.sh` holds the text it replaces), aims at
one named check, and states the expected verdict of every watched check plus the key measured
values. Expected values are computed independently from the stated dimensions; their formulas
are recorded below and the fit arithmetic is checked in Rust by
`reference_value_port_matches_hand_calculated_geometry`.

```sh
SCAD_CHECK_BIN="$CARGO_TARGET_DIR/release/scad-check" bench/reference/run.sh   # all cases
bench/reference/run.sh --only enclosure/lid_lip_interferes --keep /tmp/ref     # one case, keep files
```

`run.sh` copies each project to a temporary folder, applies the variant's replacement, runs
`scad-check validate --all`, and compares: every `CHECK_RESULT` of the project's watched checks must
equal the expected status (PASS unless the case lists another), any other check may only PASS, SKIP
or be ADVISORY, the exit code must be 0 (all pass), 1 (a FAIL) or 2 (only INCONCLUSIVE) as the
listed verdicts imply, and each listed value must be within its tolerance. It exits 1 on any
mismatch and 4 on a setup error. It needs OpenSCAD and BOSL2 like `bench/pipeline_bench.sh`.

It also runs `scad-check variants` on a two-point grid for every design. Each grid contains one
clean control and one seeded violation. The control must be bucketed `PASS`, the violation must
be `REJECTED`, and a mismatch fails the script. It prints the approval rate and median wall time
and appends both to `GITHUB_STEP_SUMMARY` when CI provides it. The Rust integration test runs the
small fit design and deliberately replaces the violating grid value with its clean value; that
mutant must make the benchmark fail.

Tolerances: lengths ±0.005 mm where the value is exact in the model (bbox, centre distance),
±0.002 mm for across-flats (OpenSCAD polygon, printed to 3 decimals), ±0.01 mm for distances
measured on meshes, ±0.5 mm³ for overlap volume, 0 for counts.

### plate (`plate/`)

80 × 60 × 4 mm plate: four Ø3.4 corner holes 6 mm from the edges, a Ø12 centre bore, four Ø4.5
holes on a 30 mm pitch circle at 45°, two 10 × 4 mm slots. `$fn = 64`.
Watched: render, connectivity, dimensions, features, topology, sensitivity.

| Case | Change | Target check | Expected verdicts (others PASS) | Reference value | Formula |
|---|---|---|---|---|---|
| `ok` | none | - | all PASS | through-holes 11; bbox z 4.000; bore across-flats 11.986 | 4 + 1 + 4 + 2; `plate_t`; 12·cos(180°/64) |
| `ok` | | | | corner ligament 4.3 mm; bolt hole at 40 ± 10.607, 30 ± 10.607 | 6 − 3.4/2; (30/2)·cos 45° |
| `corner_hole_breaks_edge` | right corner holes at x = 79 | topology | topology FAIL | ligament −0.7 mm, through-holes 9 | 80 − 79 − 1.7 < 0: both x = 79 holes open into the edge, 11 − 2 |
| `bolt_circle_wrong_pcd` | `bolt_pcd` 30 → 28 | features | features FAIL | axis offset 1.000 mm | (30 − 28)/2 |
| `plate_too_thin` | `plate_t` 4 → 3 | dimensions | dimensions FAIL | bbox z 3.000 | `plate_t` |

Not expressible: a hole that is too close to the edge but does not break out (ligament between 0
and the required edge distance). validate has no edge-distance check; only the breakout is caught,
through the through-hole count.

### enclosure (`enclosure/`)

Base 68 × 48 × 22 mm (wall 2, floor 2, 2 mm gap round a 60 × 40 × 1.6 board), four Ø6 standoffs
5 mm high with Ø2.5 × 4 mm pilot holes under the board's Ø3.2 holes (3.5 mm from each board
corner), a 20 × 15 × 10 mm component on the board, a lid with a 1.5 mm locating lip 0.2 mm inside
the walls. `relations.json` declares two board holes coaxial with their standoffs;
`attachments.json` declares the board screw at 1.6 mm from the standoff axis with
`min_material_mm` 1.5. `$fn = 48`.
Watched: render, connectivity, plan, joints, behavior, attachment, collisions, relations,
dimensions, features, topology, sensitivity.

| Case | Change | Target check | Expected verdicts (others PASS) | Reference value | Formula |
|---|---|---|---|---|---|
| `ok` | none | - | all PASS | base x 68.000; coaxial offset 0; ring 14/18; component to lid 3.4 mm | 60 + 2·2 + 2·2; same hole list; ring count below; 22 − (2 + 5 + 1.6 + 10) |
| `lid_lip_interferes` | `lip_gap` 0.2 → −0.3 (sign flipped) | collisions | collisions FAIL, behavior FAIL, assembly_sequence INCONCLUSIVE | penetration 0.300 mm; overlap 97.74 mm³ | −`lip_gap`; (64.6·44.6 − 64·44)·1.5 |
| `standoff_misses_hole` | standoffs 0.5 mm off in x | relations | relations FAIL, attachment FAIL | coaxial offset 0.500 mm | 0.5; the screw point is then 1.1 mm from the axis, inside the Ø2.5 pilot (air) |
| `connector_hits_lid` | `part_h` 10 → 14 | analytic_bounds | analytic_bounds, render, connectivity, behavior FAIL; attachment, collisions, relations INCONCLUSIVE; dimensions, features, topology, sensitivity SKIP | component to lid −0.6 mm | 22 − (2 + 5 + 1.6 + 14); the `params.scad` assert stops every render |
| `standoff_wall_thin` | `standoff_d` 6 → 3.5 | attachment | attachment FAIL | wall 0.5 mm; ring 6/18 | (3.5 − 2.5)/2; ring count below |

Ring count: the attachment check samples 6 points at r = `min_material_mm`/2 = 0.75 mm round the
point in each of the XY, XZ and YZ planes; a sample is solid when its distance from the standoff
axis lies between the pilot radius 1.25 and the standoff radius. For the point 1.6 mm from the
axis that gives 5 + 3 + 6 = 14 with radius 3 and 2 + 0 + 4 = 6 with radius 1.75; fewer than 9 is FAIL.

### gear_reduction (`scad-modeler/examples/gear_reduction`, used in place)

Module 1, 11-tooth pinion and 66-tooth spur, 20° pressure angle, Ø5 bores, `$fa = 2`, `$fs = 0.3`.
Watched: render, connectivity, behavior, collisions, mechanics, dimensions, features, topology,
sensitivity.

| Case | Change | Target check | Expected verdicts (others PASS) | Reference value | Formula |
|---|---|---|---|---|---|
| `ok` | none | - | all PASS | centre distance 38.845 mm; bore across-flats 4.991 | below; 5·cos(180°/53), 53 = ceil(min(360/2, 2.5·2π/0.3)) fragments |
| `centre_distance_textbook` | centre distance m(z1 + z2)/2 | mechanics | mechanics, collisions, behavior FAIL | centre 38.500 mm (−0.345) | (11 + 66)/2 |
| `phase_wrong` | `spur_spin` −90 (tooth faces tooth) | collisions | collisions, behavior, mechanics, dimensions FAIL; assembly_sequence INCONCLUSIVE | centre 38.845 (unchanged) | turning the spur half a pitch also swaps its x/y tooth-tip extent, so its declared bbox FAILs |
| `ratio_wrong` | spur driver ratio −0.16667 → −0.2 | mechanics | mechanics FAIL | ratio error −0.0333 | −0.2 + 11/66; the spur drifts 0.033° per pinion degree out of mesh |

Centre distance with the pinion's profile shift: x1 = 1 − z1·sin²20°/2 = 0.3566 (BOSL2 shifts
pinions under 17.1 teeth), x2 = 0; inv αw = inv 20° + 2·tan 20°·(x1 + x2)/(z1 + z2), solved by
Newton; a = m(z1 + z2)/2 · cos 20° / cos αw = 38.8453 mm.

### fit_small (`fit_small/`, copied from `scad-modeler/examples/minimal_fit`)

Ø10 × 10 mm peg and a Ø10.5 through-hole in a Ø14 × 10 mm body. The stated diametral clearance
is `(10 + 2·0.25) − 10 = 0.5 mm`; the `clearance_below_zero` seed changes `fit_gap` to −0.1 mm,
so the hole is Ø9.8 and the overlap is 0.2 mm. The mesh gate must reject it through collisions,
behavior, and fits. The existing minimal-fit behavior declaration supplies the clean control.

### fit_large (`fit_large/`, scaled minimal-fit reference)

Ø20 × 20 mm peg and a Ø20.5 through-hole in a Ø24 × 20 mm body. Its independent diametral
clearance is `(20 + 2·0.25) − 20 = 0.5 mm`. The same −0.1 mm seed produces a Ø19.8 bore and
0.2 mm interference. This changes model scale while retaining the same analytically derived
fit requirement.

### Confirmed false-PASS control

`plate/empty_part_false_pass_control` removes the top-level `plate()` call, reproducing the
non-rendering-part incident recorded in `INCIDENTS.json` (INC-2026-09-12-10). `render` and
`connectivity` must both FAIL. `plate/ok` is its clean control. The runner also executes all six
failing-first `p27_*` fixture suites with their clean controls. These cover the other confirmed
false-PASS incident classes: motion and tooth symmetry, strength, behavior and cache identity,
fastener geometry and instances, feature/dimension limits, and locked limits. They are sourced
from `INCIDENTS.json` entries `INC-2026-11-19-10` and `INC-2026-11-19-11`.

### Known failures

None: on main `fc310f8` every case above gives the expected verdicts and values.
