# NEXT — scad-rust work queue (as of 2026-12-05)

This file is the single list of open work. Each item is closed in the commit that finishes it.

## 0. Ground rules

- **No Python.** The frozen reference `openscad-cad-skills` `01c0132` is read-only. Fixes, tests, CI, install paths
  and docs here use Rust and POSIX shell only (`git ls-files '*.py'` must stay empty).
- **Platforms: Linux and macOS only.** No Windows code.
- Every fix: a test that fails on the old code and passes on the new, plus a negative case or mutant the test kills.
  Exit codes: 0 PASS, 2 not checked, 3 FAIL, 4 usage, 5 inconclusive, 1 crash only.
- Before a merge to `main`: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --release`,
  `scad-modeler/tests/run_all.sh` with non-Rust runtimes unavailable, GitHub CI green on Linux and macOS.

### Not in scope (decided 2026-12-04)

- No full GUI CAD editor and no 2D sketch constraint solver. scad-rust is a verification engine.
- No in-house CFD, thermal or topology-optimisation solvers until a real project needs one and analytic
  benchmarks exist.
- A GPU never gives the final PASS/FAIL; verdicts are computed on the CPU in f64.

## 1. v1.0.0-rc.1 / rc.2 (done 2026-12-04)

- [x] **fxa + par12** — every shell fixture runs without Python; geometry fixtures use the reference STLs captured
  from the Python run. Suite 123/123 on the Mac mini and in CI (Linux and macOS).
- [x] **gates** — FEA and dynamics verdict tests in Rust, plus `fea_real` with real Gmsh (PASS case, FAIL case,
  missing Gmsh fails under `SCAD_TEST_REQUIRE_TOOLS=1`).
- [x] **occt** — foreign STEP (B-spline, cone, sphere, torus) through OpenCASCADE behind `--features occt`.
- [x] **Merge `main` (M0, `2b85804`)** — no Windows code; `unsafe_code = forbid`; workspace lints; `rust-version` 1.98
  + msrv job; panic hook kept; CI lint/msrv, `rust-cache`, `SCAD_TEST_REQUIRE_TOOLS=1`.
- [x] **CI feature matrix** — `cargo check --no-default-features` and `cargo clippy --all-features` in the lint job.
- [x] **Render cache test** `render_cache_parity` — cold and warm runs print the same `CHECK_RESULT` lines; an edited
  `include<>` file is not served stale (fails on a mutant whose key skips includes). Library includes resolved through
  `OPENSCADPATH` are not cached at all.
- [x] **R11 docs** — `HANDOFF.md` and `parity/RUST_STATUS.md` for Linux + macOS.
- [x] **Equivalence rerun** against `01c0132`: 178/201 match; the other 23 are Python internals (15), the Python
  FEA/dynamics stub harness (2) and Python-specific cache/slicer/STEP/tessellation plumbing (6).
- [x] **Release prep** — version 1.0.0-rc.1, CHANGELOG, `release.yml` + `scripts/package-release.sh` (archive checked
  locally: sha256, `--version`, check-rules, selftest 4/4, install), installer tested in a clean folder.
- [x] **PR #3 merged (`2db1c74`), tag `v1.0.0-rc.1`** built both archives, but the macOS binary needed Homebrew `xz`;
  fixed with a static liblzma and a link gate in `release.yml`, released as `v1.0.0-rc.2`.
- [→] **OCCT in a separate process with a time limit** (exit 5 on timeout) — moved to 1.0.0.

## 2. v1.0.0 (after rc.1)

- [x] **P62 Full containment** — a small body fully inside a big one FAILs as a collision, also during a motion sweep. Already caught; locked by fixture `containment_full`.
- [x] **P78 Seat obstruction, rotated slab** — obstruction no longer shrinks the inferred width into a PASS; a rotated
  slab is not read as a feature.
- [x] **P80 Vents under 3.5 mm** — a cavity vented only by a small hole WARNs (fdm) / FAILs (sla, sls). Fixture `printability_small_vent`; parts above about 55 mm still skip the drain check (exit 2 for sla/sls).
- [x] **OCCT in a child process with a time limit** (default 120 s, `SCAD_OCCT_TIMEOUT_S`; timeout or crash = exit 5).
- [x] **R2 Mutants on critical checks (sampled, partial)** — `cargo mutants` on collisions, motion-sweep, fasteners,
  dimensions, features, bore-reachability: 3176 mutants, 1907 missed by the cargo suite. A random sample of 180 missed
  ones: 151 still survive the cargo suite, 150 also survive the shell fixtures (fixture baseline green, negative control
  caught). PR #6 adds test-only code killing 79 of the 150 (each checked by applying the mutant); ~7 look equivalent,
  ~64 remain — see "R2 residual" below.
- [x] **Rust benchmark** — rerun the planted-defect benchmark (35 defects, 9 clean controls) on Rust. Ported to `bench/pipeline_bench.sh` (no Python): **35/35 recall, 0/9 false alarms, 48 s** (`bench/RESULTS_2026-12-04.md`); the unchanged reference cases gave the same 33/35 and 9/9 on Python (626 s) and Rust (49 s).
- [x] Release `v1.0.0` (2026-12-04).

## 3. v1.0.x — evidence before new features

- [x] **A/B instrument** (PR #8, 2026-12-05) — `bench/ab_compare.sh --a BIN --b BIN PROJECT...` diffs normalised
  `CHECK_RESULT` lines and exit codes (0 same, 3 differ, 2 not run, 4 usage); fixture `ab_compare` with a negative
  case. v1.0.0 vs main on `examples/gear_reduction`: same.
- [ ] **R2 residual** — sampled survivors: 108 of 150 now killed (2026-12-04, second pass: depth gauge, mount and
  covered-hole, clearance bands, Jacobi signs, seat inference). 42 left: ~25 are `<`/`<=` edges on continuous sampled
  values or unreachable guards (practically equivalent), ~11 in `motion_sweep::gear_axes`/`run_one` need gear-pair
  fixtures, the rest need OpenSCAD renders or faceted-bore profiles. The unsampled ~1700 missed mutants are unexamined. Kill them with end-to-end tests that pin printed numbers at threshold edges (pattern:
  `dimensions::tests::tolerance_gate_pins_shorter_longer_offset_and_minkowski_bounds`).
- [ ] **R2 rest** — mutants for the remaining checkers.
- [x] **R7** (PR #10, 2026-12-05) — P61 covered by existing tests; P63 fixture `motion_period_shortcut_clearance`;
  P67 `genkit_bad_input_is_exit_4_without_panic_and_writes_nothing`; P72 `joints.json` comment; P74 `install.sh`
  from a git checkout ships tracked files only (`scripts/test_install.sh`, in CI); P75 fixture
  `drawing_hole_section_detail`. Open: P72 calibration table; P63 teeth shortcut with zero clearance.
- [x] **R8** (PR #9, 2026-12-05) — FEA with no solver and nothing measured is exit 2 (`solver-missing`), not 5;
  `safety`/`reach` that are `NaN` or <= 0 are usage errors (exit 4); `references/validation.md` documents the target
  contract and the legacy exceptions (`scad-check list --exit-map`). `NaN` audit in limits, fits, printability: done
  in the adversarial review below.
- [x] **Adversarial review** (2026-12-05) — three breaker agents (collisions/motion/seat, printability/limits/fits,
  CLI fuzz) found ~25 false PASSes, hangs and NaN outputs; no panic or exit 1. All fixed, each with a test that fails
  on the old binary: printability thresholds and drain resolution (vents under 3.5 mm, thin cavities behind
  pinholes), collisions NaN tolerances and swallowed press fits, motion-sweep period shortcut / step overflow /
  typed fields, seat diameter on a step, tilted slabs as features, strength and metal-strength NaN or out-of-range
  inputs and station-count hangs, duplicate rows in `limits.lock`, relative `check-dynamics --project-dir`,
  `stl-extent` on empty or non-finite STLs. OpenSCAD 2026.10 startup segfaults (macOS `setlocale` race in Qt) are
  retried up to 3 times when silent. Known limits, reported as not checked rather than PASS: drain widths about
  3.3–3.9 mm on a 30 mm part (voxel resolution), parts over the drain voxel budget. Open: a cavity behind a neck
  narrower than 3.5 mm (closed T-slot, captive pocket) is now flagged — calibrate on real parts; motion-sweep
  declared contacts do not apply the 25 % swallowed-part rule; metal fields `kd`, `tau_*`, `load_min_N`,
  `reliability` still default silently on non-numbers; FEA does not require decreasing mesh sizes.

## 4. v1.1 — one body registry, then the remaining gaps

- [ ] **P65 One body registry** (first: the items below build on it) — fasteners, strength and relations use the same
  part list as collisions; same bbox but different geometry told apart by symmetric-difference volume.
- [ ] **P64 Mesh-resolution interval** — facet error straddling a tolerance gives exit 5 with the `$fn` needed.
- [ ] **P66 Validation record v2** — missing hash is an error; checker, OpenSCAD and `libs.lock` versions per result.
- [ ] **P76 Approval status** — checksum state and human approval shown apart; a changed spec voids approval.
- [ ] **P79 Bevel undercut** — WARN when z/cosγ < 2/sin²α; fixture with a 12-tooth bevel.
- [ ] **P82 Examples vs joint-overlap rule** — every example validates; `max_overlap_mm3` values derived.
- [ ] **P83 Hint wording** — each FAIL hint names the part, measured vs required value, and how to fix.
- [ ] **occt** if not in rc.1.

## 5. v1.2 — agent speed and distribution

- [ ] **R10 CI time** — check that `rust-cache` hits; measure how much of the compile is Manifold.
- [ ] **R12 Spike: pure-Rust Manifold** (`larsbrubaker/manifold-rust`) — switch only if all tests pass,
  `mesh_boolean.tsv` matches, and CI or install gets measurably simpler; map its `NotClosed`/`Cancelled` errors to
  FAIL/INCONCLUSIVE, never PASS.
- [ ] **P68 Short path for one part** — measure first (median 37 commands / 17 min per part), then a short
  `SKILL.md` router with a reading budget and a CI test that every command it names exists in `scad-check --help`.
- [ ] **MCP interface** (idea) — `scad-check mcp` over stdio with JSON schemas for validate, measure, emit-part,
  check-rules.
- [ ] **Docker validator** (idea) — test-only image with scad-check, OpenSCAD, pinned BOSL2, Gmsh; no network,
  CPU/RAM/process limits, read-only file system.

## 6. Later (ideas, not commitments)

- 3D diagnostic viewer that only reads the receipt and colours failing places; computes nothing itself.
- STEP export as a smooth B-rep (OCCT or a pure-Rust kernel such as `cadcore`, after checking it in the registry).
- **P57** drawing parity rest; **P31** creep/relaxation once a cited data source exists.

## Done

- [x] macOS test temp-dir collisions: `scad_core::unique_suffix()` (`e0dbf4e`); macOS CI job added.
- [x] Windows CI job removed (`aca99de`).
- [x] **R6 / P60** bore gauge through the full depth.
- [x] **P81** nut inside part material or without a seat FAILs (`7bcfc1f`).
- [x] **P84** render and verdict cache with include/use closure, `-D` values, OpenSCAD version and env in the key;
  `rands`/`import`/`text`/`surface` bypass the cache (`17a1ca5`).
- [x] **R1–R3, R5 (Python part)** all Python removed from the repository; doctor, selftest, validate-schema in Rust
  (`15d5540`, `005e65c`).
- [x] Parallel OpenSCAD renders (`300bb26`); bevel apex check (`721fe09`); Python wording in fixtures (`4095652`).
- [x] README carries the former Python README content (`13246dc`); the Python README points here.
