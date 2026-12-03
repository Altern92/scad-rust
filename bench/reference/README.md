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
