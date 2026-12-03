# NEXT — Rust work queue (as of 2026-12-03)

## 0. Ground rules

- **Python is frozen.** `openscad-cad-skills` at `01c0132` is the functional reference only: read it to learn the
  intended behaviour, do not develop it further. New features and fixes land here, in Rust.
- **Platforms: Linux and macOS only.** Linux in CI, macOS on the Mac mini and in the CI `macos` job. No Windows work
  (the Windows CI job was removed in `aca99de`).
- **No Python parity corpus.** The 2.5 h record/replay run was dropped. Correctness evidence is the Rust tests plus the
  Python fixture suite run against the Rust engine (§1).
- Every fix: a test that fails on the old code and passes on the new, plus a negative case or mutant the test kills.
  Exit codes: 0 PASS, 2 not checked, 3 FAIL, 4 usage, 5 inconclusive, 1 crash only.
- Run before a PR: `cargo test --workspace --release --locked --no-fail-fast --manifest-path scad-modeler/rust/Cargo.toml`
  (about 13 s of test time on the Mac mini, 219 tests at `e0dbf4e`).

## 1. Make Rust the default engine (replaces the parity gate)

- [ ] **R1 Fixture suite on Rust.** Run `scad-modeler/tests/run_all.sh` with `SCAD_ENGINE=rust` on Linux and macOS;
  every fixture that passes on Python `01c0132` must pass. List each difference as a Rust bug or a documented,
  intended change. Add this run to CI.
- [ ] **R2 Semantic mutants on Rust.** Port `tests/semantic_mutants.tsv` to Rust source mutations (or a cargo-mutants
  run on the checker crates); every listed mutant must be KILLED.
- [ ] **R3 Remaining Python helpers.** `_engine.py` still runs these in Python: `doctor`, `markers`, `mesh_python`,
  `scad_tessellation`, `selftest`, `volume_formula`. Rust already has `markers.rs`, `tessellation.rs` and
  `volume_formula.rs`; switch them, or delete the helper if nothing calls it.
- [ ] **R4 Install path.** The skill installed from `openscad-cad-skills` (`install.sh` / `deploy_to_canon.sh`) must
  ship the `scad-check` binary built here (`scripts/setup_rust.sh`) for macOS arm64 and Linux x64, with a version check.
- [ ] **R5 Delete Python fallbacks** once R1 and R2 are green: `scripts/legacy/`, the `py` and `diff` modes in
  `_engine.py`, and the Windows-only code (`windows_project_alias.rs`, `.exe` branches) if no longer needed.

## 2. Port Python changes made after the Rust reference

The Rust port pins `openscad-cad-skills` `3fa5f1f` (`bench/reference/README.md`). Python changed after that:

- [ ] **R6 P60 bore gauge through the full depth** (Python `5072adc`, PR #23, `check_bore_reachability.py`). A
  faceted Ø5 `$fn=32` hole must PASS (Python had a 0.0196 mm³ false FAIL), and the `fits_seat_unchecked` mutant must
  be KILLED, not NOT_APPLICABLE.
- [ ] **R7 Confirm PRs #1–#11 are in Rust.** They are inside `3fa5f1f`, but this has not been checked: P61
  (uncacheable inputs), P63 (period-shortcut tolerance), P67 (GenKit input contract), P72, P74, P75 (drawing open
  ends). One test per item that would fail without it.

## 3. Open items moved from the Python NEXT.md

| Item | What | Done when |
|---|---|---|
| **P62** Full containment | A small body fully inside a big one has no intersecting faces | volume test FAILs it as a collision, also during a motion sweep |
| **P64** Mesh-resolution interval | facet error ΔD = D(1 − cos(π/n)) straddles a tolerance limit | exit 5 INCONCLUSIVE with the `$fn` needed |
| **P65** One body registry | `fasteners`, `strength`, `relations` ignore the missing-part list that collisions uses | all gates use one registry; same-bbox different geometry told apart by symmetric-difference volume |
| **P66** Validation record v2 | `params.scad` still listed in a single-file record; empty source list could be signed | missing hash = error; checker version per result |
| **P76** Approval status | checksum state and human approval shown together | shown apart; no human action = "waiting"; changed spec voids approval |
| **P78** Seat obstruction, rotated slab | obstruction shrinks the inferred width into a PASS; rotated slab read as a feature | both FAIL / not a feature |
| **P79** Bevel undercut | — | WARN when z/cosγ < 2/sin²α (17.1 at 20°); fixture with a 12-tooth bevel |
| **P80** Vents under 3.5 mm | a cavity vented only by a 2 mm hole passes | WARN (fdm) / FAIL (sla, sls), like a sealed cavity |
| **P81** Nut against the parts | nut inside part material or without a seat passes | FAIL |
| **P82** Examples vs joint-overlap rule | solid pins need `max_overlap_mm3` with a derivation | every example validates; values derived or real fixes |
| **P83** Hint wording | fixtures only check that a hint exists | FAIL hints checked for part name and numbers; format per hint: what happened, measured vs required value, how to fix (idea from [SimpleCADAPI](https://github.com/PhySpace/SimpleCADAPI) error messages, no code taken) |
| **P84** Safe render caching | Rust has no render cache yet | cache with invalidation for every reachable input (includes, BOSL2, fonts, unseeded `rands()`); take the include/use list from OpenSCAD's own `-d deps_file` (supported by the installed OpenSCAD, not used by scad-rust yet) instead of parsing; `--summary-file` gives render stats as JSON |
| **P85** Motion sweep between samples | `motion_sweep.rs` checks only sampled angles (`step_deg`, default 2.0), so a thin clash between two samples can PASS | fixture with a clash narrower than one step FAILs; fix via `parry3d` nonlinear shape casting (CCD) or adaptive refinement, without needing a tiny global step |
| **P68** Short path for one part | skill runs took a median 37 commands / 17 min | measured four-mode experiment on Linux/macOS, then the routing change |
| **P57** Drawings rest | drawing checker is a first native version | parity with the Python drawing fixtures |
| **P31** Creep / relaxation | no per-material creep data | data source with citation, then a gate |

## 4. Rust-specific open ends

- [ ] **R8 Exit codes that differ from Python** (from `parity/RUST_STATUS.md`): FEA with a missing solver venv exits 5
  in Rust, 2 in Python; decide one contract and test it. Same for the `NaN` threshold diagnostic and the rules records
  that expect exit 1.
- [ ] **R9 `cargo fmt --check` fails on the current branch** (it already did before `e0dbf4e`). Format once in its own
  commit, then add a fmt and clippy step to CI.
- [ ] **R10 CI time.** Each job takes ~8–10 min, almost all of it compiling. Check that `rust-cache` hits on the
  second run; if not, fix the cache key.
- [ ] **R11 Docs.** `HANDOFF.md` and `parity/RUST_STATUS.md` still describe Windows and the parity corpus. Rewrite
  them for Linux + macOS and the R1 gate.
- [ ] **R12 Spike: pure-Rust Manifold.** Try [`manifold-rust`](https://github.com/larsbrubaker/manifold-rust)
  (Apache-2.0, port of Manifold 3.5.4 plus an exact-arithmetic "robust" boolean engine) in place of
  `manifold3d =0.4.2` (C++ via FFI, needs `cmake`). Call sites: `scad-mesh/src/boolean.rs`,
  `scad-checks/src/collisions.rs`, `scad-checks/src/subfeature_overlap.rs`. On its own branch: first measure how much
  of the CI compile time is Manifold (R10); switch only if all tests pass, `scad-mesh/tests/data/mesh_boolean.tsv`
  matches, and CI or install gets measurably simpler (R4). Risk: young project (2026-03), one maintainer.
- [ ] **R13 Fuzzing.** No fuzz targets exist. Add `cargo-fuzz` targets for the STL loader, STEP import and the JSON
  declaration parsers (`joints.json`, `drawing.json`, contacts). Done when a long run (e.g. overnight) shows no
  panic/OOM and every crash found is a regression test.
- [ ] **R14 Machine-readable output (low priority).** `Outcome` already carries `json`; add `--format json` with a
  versioned schema for all checkers, later SARIF for GitHub annotations. Useful for CI and a future viewer app. Split
  `scad-check/src/main.rs` (1782 lines) by command domain only after R5 removes the Python CLI emulation.

## Done

- [x] macOS test temp-dir collisions: `scad_core::unique_suffix()` (`e0dbf4e`); macOS CI job added; 219/219 three runs
  in a row on the Mac mini.
- [x] Windows CI job removed (`aca99de`).
