# R12 spike: `manifold-rust` backend

Measured on 2026-12-06 in the offline workspace. The feature is opt-in with
`scad-mesh/manifold-rust`; default builds continue to use the `manifold3d`
C++ backend. Both implementations expose `intersection`, `difference`,
`union`, `intersection_prepared`, and `PreparedSolid`.

## Boolean tests

| Backend | Tests | Result |
|---|---|---|
| `manifold3d` C++ (default) | `scad-mesh --lib --test golden_boolean` | 13 passed, 0 failed (11 unit + 2 golden) |
| `manifold-rust` 0.19.6 | `scad-mesh --features manifold-rust --lib --test golden_boolean` | 11 passed, 0 failed (9 unit + 2 golden) |

Rust unit coverage includes engine status conversion (`NotClosed`, `Cancelled`,
`NotManifold`, `InvalidConstruction` all return `Err`) and measured mesh output
for union/difference. Both backends passed every row in
`crates/scad-mesh/tests/data/mesh_boolean.tsv`. The test `golden_section` is
outside the boolean fixture set and cannot render here because sandbox OpenSCAD
aborts with Qt's `NEON` processor-feature error.

The required default workspace nextest run completed 575 tests: 573 passed,
2 failed, 3 skipped. Failures were `golden_section_matches_bore_fixture_loops`
(OpenSCAD/Qt `NEON`) and
`timeout_kills_the_process_group_and_is_inconclusive` (sandbox process-group
behavior). Neither was changed. Full workspace nextest was run only on the
default/C++ configuration; the Rust feature configuration was run for the
scad-mesh unit and boolean golden tests above.

## TSV measured volume comparison

Volume is from each returned mesh's `metrics().volume`; difference is measured
volume minus the TSV's expected volume (mm³). Both backends produced identical
printed values for all five inputs at the reported precision.

| Case | Expected mm³ | C++ measured mm³ | C++ delta mm³ | Rust measured mm³ | Rust delta mm³ |
|---|---:|---:|---:|---:|---:|
| `p27_overlap` | 7907.24162290101 | 7907.241622901000 | -0.000000000009 | 7907.241622901000 | -0.000000000009 |
| `identical` | 640 | 640.000000000000 | 0 | 640.000000000000 | 0 |
| `overlap` | 320 | 320.000000000000 | 0 | 320.000000000000 | 0 |
| `face_contact` | 0 | 0.000000000000 | 0 | 0.000000000000 | 0 |
| `separated` | 0 | 0.000000000000 | 0 | 0.000000000000 | 0 |

## Build and artifact measurements

Clean package build wall time (`cargo clean -p scad-mesh -p manifold-rust` before
each run; offline, debug profile):

| Backend | `cargo build -p scad-mesh` elapsed |
|---|---:|
| C++ default | 0.36 s |
| Rust feature | 1.61 s |

Debug `.rlib` file sizes measured after build with `ls -lh`:

| Artifact | Size |
|---|---:|
| `scad-mesh`, C++ default | 5.6 MiB |
| `scad-mesh`, Rust feature | 5.4 MiB |
| `manifold-rust` dependency | 39 MiB |

The dependency artifact is separate from the `scad-mesh` rlib; the Rust
feature adds it to downstream link inputs. These are unoptimized debug artifacts,
not final application executable sizes.
