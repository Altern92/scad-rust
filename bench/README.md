# Rust validation pipeline benchmark

Build the CLI from the repository root:

```sh
cargo build --release --locked --offline -p scad-check --manifest-path scad-modeler/rust/Cargo.toml
```

Then run `bench/pipeline_bench.sh`. It invokes `scad-modeler/scripts/validate_scad.sh --all`, which wraps `scad-check`. Set `SCAD_CHECK_BIN` to the built executable if it is not on `PATH`, for example `SCAD_CHECK_BIN="$CARGO_TARGET_DIR/release/scad-check" bench/pipeline_bench.sh`.

A full run needs OpenSCAD and BOSL2 at the reference identity `92d697c` (as recorded by the reference benchmark), matching the project environment check. Each case gets a fresh copy of the clean two-part project and one seeded mutation or legitimate control. `--list` prints all case names and labels without running validation; `--only NAME` selects one case; `--keep DIR` retains generated projects for inspection.

The benchmark prints observed results. Results must be measured by running it in an environment with the required tools; do not copy or infer results from reference reports.

## External benchmark subset

`bench/external/` runs `scad-check` on files from public sets (Thingi10K broken meshes, CADPrompt with
CADTestBench box tests, CADEngBench STEP parts) against their published or independently computed
results. Data is fetched by hash, never committed; see `bench/external/README.md`.

## Comparing two CLI builds

Run `bench/ab_compare.sh --a BIN_A --b BIN_B PROJECT_DIR...` to validate each project
against both binaries in separate fresh copies. It compares normalized `CHECK_RESULT`
lines and exit codes, prints a unified diff for mismatches, and exits 0 when all match,
3 when any differ, 2 when a project cannot be run, or 4 for usage errors. The shell
fixture at `scad-modeler/tests/fixtures/ab_compare/run_test.sh` covers identical and
deliberately modified binaries; set `SCAD_CHECK_BIN` or `CARGO_TARGET_DIR` to select
the debug build used by that fixture.

Exit expectations follow `scad-modeler/contract/exit_map.tsv` and the Rust CLI contract: reference FAIL exit 1 maps to Rust FAIL exit 3; reference INCONCLUSIVE exit 2 maps to Rust INCONCLUSIVE exit 5; the environment gate's reference exit 5 maps to Rust exit 5. Controls require PASS exit 0. Defect cases must also contain the matching `CHECK_RESULT <gate>=<STATUS>` line. The validator currently returns legacy aggregate codes 1 for FAIL and 2 for INCONCLUSIVE; the benchmark normalizes those observed outcomes to the CLI contract (3 and 5) before scoring. The `env=FAIL` case uses the environment gate's mapped exit 5.

## Changes from the 2026-11-01 reference run

Measured on 2026-12-04: run unchanged, the reference cases gave the same result on the frozen Python
skill (`01c0132`, 626 s) and on Rust (49 s): 33/35 recall and 9/9 false alarms. The clean
project predated rules added later, so this port updates it and two cases:

- The clean project declares `NO_RETENTION` on both plates and has a minimal `behavior.json`
  (a project with two printable parts now needs one).
- `ctl_no_joint_excused` lists the loose clip in `behavior.json` `"spares"`.
- `motion_without_assembly` also removes `behavior.json`, which renders through the removed `assembly.scad`.
- `unknown_part_in_dispatch` now expects `render=FAIL`: the misspelled dispatch name reaches
  `assert(false, ...)`, so the assembly does not render. Both implementations report that FAIL, which
  is stricter than the old `collisions=INCONCLUSIVE`.

## Confirmed false PASSes (added 2026-12-05)

Every false PASS confirmed by the adversarial review (PR #12) and by the H2 property tests
(PR #21) that the validate pipeline can express is a planted defect with a clean control.
Each defect PASSed its named gate on the v1.0.0 release binary; each control is green on both.

| Defect | Gate | Control |
|---|---|---|
| `motion_pose_overflow`: `range_deg` 1e308 with `ratio` 1e10 (H2) | mechanics | `ctl_motion_hinge` |
| `motion_step_underflow`: `step_deg` 1e-300 | mechanics | `ctl_motion_hinge` |
| `motion_clearance_as_text`: `"min_clearance_mm": "0.5"` | mechanics | `ctl_motion_hinge` |
| `motion_period_shortcut`: `teeth` 2000 hides a stop beside the swing | mechanics | `ctl_motion_hinge` |
| `press_fit_swallowed`: cover sunk 1.985 mm into the plate, window 0-3 mm | collisions | `ctl_press_fit_surface` (0.2 mm) |
| `limits_looser_duplicate`: looser `max_gap` row before the locked one | limits | `ctl_limits_duplicate_same` |
| `bore_seat_on_step`: seat depth inferred past a 3 mm step | bore_reachability | `ctl_bore_seat_open` |
| `attachment_tilted_plain`: m3 boss declared on a plain fin tilted 30 deg | attachment | `ctl_attachment_tilted_boss` |
| `strength_snap_self_locking`: lead 80 deg, friction 0.5, mate limit 10 N | strength | `ctl_strength_snap` |
| `strength_nan_allowable`: `"max_strain": "nan"` | strength | `ctl_strength_snap` |

`attachment_tilted_plain` also PASSed on main before this change: a world-aligned face of the
plate 8 mm from the point (outside the 5 mm sample cube) sent the local frame back to the world
grid. `attachment.rs` now also tries the frame of the nearest face.

Not expressible here, covered by shell fixtures and unit tests instead:

- NaN or out-of-range CLI thresholds (`--min-clearance nan`, `--overhang-deg nan`, `--layer 1e-300`):
  validate passes its own fixed values. `h1_number_boundary`.
- Printability drain (vents under 3.5 mm, thin cavity behind a pinhole): printability is ADVISORY
  in validate, so it cannot fail the pipeline. `printability_drain_resolution`, `printability_small_vent`.
- `stl-extent` on an empty or NaN STL: validate never passes such a mesh to it. `stl_extent::tests::rejects_empty_and_non_finite_geometry`.
- `check-dynamics` with a relative `--project-dir`: a usage bug, not a false PASS. `dynamics_relative_project`.
- Strength beam spans of 1e12 mm (hang): `strength_invalid_inputs`.
