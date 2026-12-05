# NEXT — scad-rust work queue (as of 2026-12-05)

This file is the single list of open work. Each item is closed in the commit that finishes it.

**Direction (replanned 2026-12-05).** scad-rust is an evidence engine for engineering designs, not a CAD editor. The
order is: make the existing verdicts hard to fool (v1.0.x), give every check one shared model of parts, requirements
and evidence (v1.1), make that usable by AI agents and CI (v1.2), then add new physics and standards on top
(v1.3 and later). A version starts only when the one before it has its gate items closed; ideas under v2.0 are not
commitments.

## 0. Ground rules

- **No Python.** The frozen reference `openscad-cad-skills` `01c0132` is read-only. Fixes, tests, CI, install paths
  and docs here use Rust and POSIX shell only (`git ls-files '*.py'` must stay empty).
- **Platforms: Linux and macOS only.** No Windows code.
- Every fix: a test that fails on the old code and passes on the new, plus a negative case or mutant the test kills.
  Exit codes: 0 PASS, 2 not checked, 3 FAIL, 4 usage, 5 inconclusive, 1 crash only.
- **Not checked is never PASS.** A requirement with no executed check is reported as unverified; a measurement whose
  uncertainty straddles a limit is INCONCLUSIVE (exit 5), not PASS.
- Before a merge to `main`: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --release`,
  `scad-modeler/tests/run_all.sh` with non-Rust runtimes unavailable, GitHub CI green on Linux and macOS.
- Big files (`validate.rs`, `motion_sweep.rs`, `step.rs`) are split only in a PR that already changes them for a
  feature or fix, never as a refactor on its own.

### Not in scope (decided 2026-12-04, extended 2026-12-05)

- No full GUI CAD editor and no 2D sketch constraint solver. scad-rust is a verification engine.
- No in-house CFD, thermal or topology-optimisation solvers until a real project needs one and analytic
  benchmarks exist.
- A GPU never gives the final PASS/FAIL; verdicts are computed on the CPU in f64.
- No in-house B-rep kernel and no rewrite of OpenSCAD; use OpenSCAD, Manifold, OCCT and external solvers through
  adapters.
- Pure Rust is a preference, not a goal: a C/C++ dependency stays if replacing it costs reliability or test parity.
- Declarations written by an AI (`joints.json`, `limits.lock`, load cases, materials) are inputs to check, never
  evidence on their own.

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

## 3. v1.0.x — make the existing verdicts hard to fool

Gate to leave v1.0.x: the three "hardening" items below are closed and the planted-defect benchmark still gives
35/35 recall and 0/9 false alarms.

- [x] **A/B instrument** (PR #8, 2026-12-05) — `bench/ab_compare.sh --a BIN --b BIN PROJECT...` diffs normalised
  `CHECK_RESULT` lines and exit codes (0 same, 3 differ, 2 not run, 4 usage); fixture `ab_compare` with a negative
  case. v1.0.0 vs main on `examples/gear_reduction`: same.
- [x] **R7** (PR #10, 2026-12-05) — P61 covered by existing tests; P63 fixture `motion_period_shortcut_clearance`;
  P67 `genkit_bad_input_is_exit_4_without_panic_and_writes_nothing`; P72 `joints.json` comment; P74 `install.sh`
  from a git checkout ships tracked files only (`scripts/test_install.sh`, in CI); P75 fixture
  `drawing_hole_section_detail`. Open: P72 calibration table; P63 teeth shortcut with zero clearance.
- [x] **R8** (PR #9, 2026-12-05) — FEA with no solver and nothing measured is exit 2 (`solver-missing`), not 5;
  `safety`/`reach` that are `NaN` or <= 0 are usage errors (exit 4); `references/validation.md` documents the target
  contract and the legacy exceptions (`scad-check list --exit-map`). `NaN` audit in limits, fits, printability: done
  in the adversarial review below.
- [x] **Adversarial review** (PR #12, 2026-12-05) — three breaker agents (collisions/motion/seat,
  printability/limits/fits, CLI fuzz) found ~25 false PASSes, hangs and NaN outputs; no panic or exit 1. All fixed,
  each with a test that fails on the old binary: printability thresholds and drain resolution (vents under 3.5 mm,
  thin cavities behind pinholes), collisions NaN tolerances and swallowed press fits, motion-sweep period shortcut /
  step overflow / typed fields, seat diameter on a step, tilted slabs as features, strength and metal-strength NaN or
  out-of-range inputs and station-count hangs, duplicate rows in `limits.lock`, relative `check-dynamics
  --project-dir`, `stl-extent` on empty or non-finite STLs. OpenSCAD 2026.10 startup segfaults (macOS `setlocale`
  race in Qt) are retried up to 3 times when silent. Known limits, reported as not checked rather than PASS: drain
  widths about 3.3–3.9 mm on a 30 mm part (voxel resolution), parts over the drain voxel budget.

**Hardening (gate items):**

- [ ] **H1 Validated numbers at the input boundary** — one parser layer (`FiniteF64`, `PositiveF64`, `NonNegF64`,
  `Angle0To90` or equivalent) used by every JSON/CLI reader, instead of the per-checker `NaN` guards added in the
  adversarial review. Done when: `grep` finds no raw `as_f64()` on user input outside that layer; the leftover metal
  fields (`kd`, `tau_*`, `load_min_N`, `reliability`) are covered; one fixture per reader feeds `NaN`, `inf`, a negative
  and a wrong JSON type and gets exit 4.
- [ ] **H2 Property and fuzz tests** — `proptest` (stable Rust) on the parsers and the geometry entry points
  (STL reader, `limits.lock`, `joints.json`, motion paths): no panic, no exit 1, no PASS on non-finite input.
  `cargo-fuzz` needs nightly, so it runs as an optional local or scheduled job, not in the merge gate.
- [ ] **H3 Cache and dependency attacks** — tests that the render/verdict cache cannot serve a stale PASS:
  edited `use<>` chain, swapped library under the same path, changed `-D` value, changed OpenSCAD binary, clock skew,
  truncated cache entry. Each attack ends in a cache miss or exit 2/5, never a reused PASS.
- [ ] **Open from the adversarial review** — a cavity behind a neck narrower than 3.5 mm (closed T-slot, captive
  pocket) is now flagged: calibrate on real parts; motion-sweep declared contacts do not apply the 25 % swallowed-part
  rule (moved to v1.3, M5).

**Optional (only if time is left before v1.1):**

- [ ] **R2 residual** — sampled survivors: 108 of 150 now killed (2026-12-04, second pass: depth gauge, mount and
  covered-hole, clearance bands, Jacobi signs, seat inference). 42 left: ~25 are `<`/`<=` edges on continuous sampled
  values or unreachable guards (practically equivalent), ~11 in `motion_sweep::gear_axes`/`run_one` need gear-pair
  fixtures, the rest need OpenSCAD renders or faceted-bore profiles. The unsampled ~1700 missed mutants are unexamined. Kill them with end-to-end tests that pin printed numbers at threshold edges (pattern:
  `dimensions::tests::tolerance_gate_pins_shorter_longer_offset_and_minkowski_bounds`).
- [ ] **R2 rest** — mutants for the remaining checkers.

## 4. v1.1 — one verification core

Everything later builds on this. Gate: every existing checker reads parts from the registry, every result lands in a
Validation Record v2, and the coverage matrix shows unverified requirements as unverified.

- [ ] **P65 Engineering model (body registry, extended)** (first) — one in-memory model with stable IDs for Body, Part,
  Instance, Feature, Material, Joint, LoadCase, Requirement and Evidence. Fasteners, strength, relations and collisions
  use the same part list; same bbox but different geometry told apart by symmetric-difference volume. The existing
  JSON declarations (`joints.json`, `limits.lock`, `attachments.json`, `behavior.json`, load files) are imported into
  it; their formats do not change in this step. No new physics here.
- [ ] **Units in types** — `Length`, `Angle`, `Force`, `Stress`, ... as newtypes at the model boundary, introduced
  checker by checker while P65 touches them; mm and N stay the stored units.
- [ ] **P64 Measurement uncertainty (was: mesh-resolution interval)** — every measured value carries an interval
  (facet error from `$fn`, voxel pitch, sampling step). An interval that straddles the limit gives exit 5 and names what
  would resolve it (the `$fn`, pitch or step needed).
- [ ] **P66 Validation Record v2** — per result: checker version, input geometry hash, OpenSCAD version, `libs.lock`
  hash, environment, measured value with its uncertainty, limit, verdict. A missing hash is an error. Schema
  documented and versioned.
- [ ] **Requirement coverage matrix** — `scad-check coverage`: each requirement → the checks that ran on it → verdict.
  A requirement with no check is listed as unverified, and the overall result can never be PASS while one is.
- [ ] **P76 Approval status** — checksum state and human approval shown apart; a changed spec, geometry hash or
  checker version voids approval.
- [ ] **Release gate** — `scad-check release-gate --profile <name>`: fail-closed (any FAIL, INCONCLUSIVE, not checked
  or unapproved required item blocks). The agent `stop_gate` hook stays fail-open; the two are documented apart.
  Note in the docs: HMAC receipts are not independent proof while the agent runs with the same OS rights as the
  checker; independent proof is the sandboxed validator (v1.2).
- [ ] **P79 Bevel undercut** — WARN when z/cosγ < 2/sin²α; fixture with a 12-tooth bevel.
- [ ] **P82 Examples vs joint-overlap rule** — every example validates; `max_overlap_mm3` values derived.
- [ ] **P83 Hint wording** — each FAIL hint names the part, measured vs required value, and how to fix.

## 5. v1.2 — AI agents and CI

- [ ] **Result schema** (first) — one stable JSON result format (from the Validation Record v2) for every command,
  with a schema file and a compatibility test; `CHECK_RESULT` lines stay for humans.
- [ ] **MCP interface** — `scad-check mcp` over stdio with JSON schemas for validate, measure, emit-part, check-rules,
  coverage; returns the result schema above, no free-text parsing.
- [ ] **Sandboxed validator** (was: Docker validator) — test-only image with scad-check, OpenSCAD, pinned BOSL2, Gmsh;
  no network, CPU/RAM/process limits, read-only file system. Its receipts are the independent proof the release gate
  can require.
- [ ] **Incremental validation** — a dependency graph from inputs (files, `-D` values, libraries) to checks, so a change
  reruns only what depends on it; correctness is checked against a full run (A/B instrument).
- [ ] **Stable CLI/API** — commands, exit codes and the result schema frozen under semver; breaking changes only in a
  major version.
- [ ] **R10 CI time** — check that `rust-cache` hits; measure how much of the compile is Manifold.
- [ ] **R12 Spike: pure-Rust Manifold** (`larsbrubaker/manifold-rust`) — switch only if all tests pass,
  `mesh_boolean.tsv` matches, and CI or install gets measurably simpler; map its `NotClosed`/`Cancelled` errors to
  FAIL/INCONCLUSIVE, never PASS.
- [ ] **P68 Short path for one part** — measure first (median 37 commands / 17 min per part), then a short
  `SKILL.md` router with a reading budget and a CI test that every command it names exists in `scad-check --help`.

## 6. v1.3 — mechanisms

- [ ] **M1 Continuous collision detection** — time of impact by conservative advancement between sweep samples
  (`parry3d` is already a dependency of `scad-mesh`; FCL as a reference for test cases). When a collision cannot be
  excluded between samples the verdict is INCONCLUSIVE, not PASS.
- [ ] **M2 Kinematic graph** — joints with degrees of freedom, closed loops detected, under/over-constrained
  assemblies reported.
- [ ] **M3 Assembly path** — can each part reach its place along a declared or searched path without collision.
- [ ] **M4 Tool access** — screwdriver/hex key/wrench envelope reaches each fastener.
- [ ] **M5 Swallowed declared contacts** — motion-sweep applies the 25 % swallowed-part rule to declared contacts, as
  `collisions` already does.

## 7. v1.4 — physics with evidence

- [ ] **Materials database** — every value with a cited source and an uncertainty; no value without a source (the
  P31 rule). Printed parts get orthotropic values.
- [ ] **Load cases and combinations** — named load cases from the model; combinations checked, worst case reported.
- [ ] **FEA verification** — analytic benchmarks (beam, plate with hole, pressure vessel) in CI; a FEA result requires
  a mesh-convergence series (decreasing mesh sizes), otherwise exit 5. Verification, convergence and validation are
  reported as separate items.
- [ ] **External solver adapters** — CalculiX first, behind the same result schema; missing solver = exit 2.
- [ ] **Orthotropic FEA for printed parts** — after the materials database.

## 8. v1.5 — standards and exchange

- [ ] **STEP AP242 with PMI** — read tolerances and annotations; export a smooth B-rep through OCCT (the "STEP export"
  idea from Later).
- [ ] **GD&T checks** on the PMI read above.
- [ ] **NIST test models** as a benchmark for STEP/PMI reading.

## 9. v1.6 — manufacturing

- [ ] **Manufacturing profiles** — fdm/sla/sls/CNC rule sets as data, versioned.
- [ ] **Slicer and G-code gate** — slice with a pinned slicer and check the G-code (supports, bridges, first layer)
  against the profile.
- [ ] **3D diagnostic viewer** — reads the Validation Record and colours failing places; computes nothing itself.

## 10. v2.0 — ideas, not commitments

- Parametric optimisation over checked designs (search only among variants that pass the gate).
- Distributed validation — only after measuring that single-machine runs are the bottleneck.
- Metrology import (measured part vs model).
- **P57** drawing parity rest; **P31** creep/relaxation once a cited data source exists.

## 11. After v2.0 — ideas from the Obsidian vault (not commitments)

Collected 2026-12-05 from the vault notes "scad-rust GPU CAE vizija", "Rust crate'ai 3D validacijai" and
"scad-rust plano auditas 2026-12-03". Each idea has an entry gate; nothing starts before its gate is measured.

| Idea | Entry gate |
|---|---|
| **SDF / voxel whole-part audit** (`scad-sdf`) — finds undeclared problems: thin walls, closed cavities, blocked channels, small gaps, unreachable faces. First on the CPU (`rayon`) | P65 done; at least 3 real incidents that declarations missed |
| **Monte Carlo tolerances** on `check_stackup` — expected scrap rate, most sensitive dimensions | `check_stackup` has unit tests and a source of real deviation data exists |
| **Printability 2.0** — search over many print orientations (supports, bridges, weak layers, material) | manufacturing profiles (v1.6) exist |
| **Modal analysis** (`scad-modal`) — natural frequencies of motor mounts, robot arms, drives | FEA verification set (v1.4) green on Linux and macOS |
| **Thermal** (`scad-thermal`) — temperature, thermal expansion, gap change in use | same as modal; a real project needs it |
| **GPU compute backend** (`scad-compute` with `-cpu` reference, `-wgpu`, `-cuda`) — shared BVH and buffers for one validation session; GPU only as a conservative pre-filter, final verdict on the CPU in f64 | a CPU version of the check exists and takes > 10 s on a real model |
| **Automatic repair** (`scad-repair`) — the agent applies fixes from structured FAIL hints | P83 hint fields stable; P68 shows the agent fixes ≥ 80 % of FAILs in ≤ 2 tries |
| **Parametric diagnostics** — a FAIL names the parameter that controls it (`check_sensitivity`) | result schema (v1.2) stable |
| **Component library** with source and reliability tag per part | P65 done; stable release |
| **Reference project: parametric electronics enclosure with lid** — GenKit template + `examples/` project checked end to end (locked joints, FAIL tied to a parameter, export and report of the same version) | Validation Record v2 and P83 done |
| **Published crates** — `scad-decl` (`// EXPECTED_*` parser), `mesh-invariants` (watertight, components, genus, volume), `scad-gates`; contribute to `mesh-repair` upstream instead of copying it. Acceptance criteria MI-01…MI-20 are in the vault note | stable API (v1.2); registry check that the niche is still empty |
| **Viewer as a product** — the read-only viewer (v1.6) with licence, platforms and price | the viewer has real users; ownership of the Rust code clarified |
| **CFD** (Lattice Boltzmann), **topology optimisation**, **parameter optimiser** | separate products; only for a concrete project with analytic benchmarks (see Not in scope) |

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
