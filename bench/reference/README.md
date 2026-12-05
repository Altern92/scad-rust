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

Three small projects, each with a correct version and deliberately broken variants. Every
variant changes one line of the correct project (`run.sh` holds the text it replaces), aims at
one named check, and states the expected verdict of every watched check plus the key measured
values. The expected values come from the dimensions alone, by the formulas below;
`python3 -I reference_values.py` recomputes them without scad-check or OpenSCAD.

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

