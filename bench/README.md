# Rust validation pipeline benchmark

Build the CLI from the repository root:

```sh
cargo build --release --locked --offline -p scad-check --manifest-path scad-modeler/rust/Cargo.toml
```

Then run `bench/pipeline_bench.sh`. It invokes `scad-modeler/scripts/validate_scad.sh --all`, which wraps `scad-check`. Set `SCAD_CHECK_BIN` to the built executable if it is not on `PATH`, for example `SCAD_CHECK_BIN="$CARGO_TARGET_DIR/release/scad-check" bench/pipeline_bench.sh`.

A full run needs OpenSCAD and BOSL2 at the reference identity `92d697c` (as recorded by the reference benchmark), matching the project environment check. Each case gets a fresh copy of the clean two-part project and one seeded mutation or legitimate control. `--list` prints all case names and labels without running validation; `--only NAME` selects one case; `--keep DIR` retains generated projects for inspection.

The benchmark prints observed results. Results must be measured by running it in an environment with the required tools; do not copy or infer results from reference reports.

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
