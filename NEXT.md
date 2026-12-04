# NEXT — Rust work queue (rewritten 2026-12-03 from the plan audit)

Source of this plan: the 2026-12-03 plan audit (kept outside the repo) (independent audit at `2ea63a7`, Lithuanian). Section
numbers like "audit §5.5" point there for detail. Item IDs are kept from the previous queue; `N*` items are new.

## 0. Ground rules

- **Product:** mechanical verification and CI for code-generated CAD (OpenSCAD today; STL/STEP + declarations as the
  frontend-agnostic core). Not a CAD modeler: no parametric modeler, sketch constraints, B-rep modeling, GPU or new
  physics until the gates in §4 are met.
- **Python is frozen.** `openscad-cad-skills` at `01c0132` is the behaviour reference only. Fixtures and mutant tables
  live in this repo (synced once in N1); the reference repo is never edited.
- **Platforms: Linux and macOS only.** No Windows code (N6 deletes what is left).
- **Exit codes:** 0 PASS, 2 not checked, 3 FAIL, 4 usage, 5 inconclusive, 1 crash only. "Nothing declared" is 2, never 0.
- **Every change:** a test or fixture that fails on the old code and passes on the new, plus a negative case or mutant
  it kills. A fixture expectation may change only with an entry in `tests/INTENDED_DIFFERENCES.md` (Python behaviour,
  Rust behaviour, reason, owner approval).
- **Before a PR** (with `export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"`; cargo is not on the non-login PATH):
  ```sh
  cargo fmt --check --manifest-path scad-modeler/rust/Cargo.toml
  cargo clippy --workspace --all-targets --locked --manifest-path scad-modeler/rust/Cargo.toml -- -D warnings   # after N2
  OPENSCAD="$HOME/.local/bin/openscad" cargo test --workspace --release --locked --no-fail-fast --manifest-path scad-modeler/rust/Cargo.toml
  SCAD_ENGINE=rust bash scad-modeler/tests/run_all.sh   # after M1
  ```
  Baseline at `2ea63a7`: 224 tests pass in ~14 s with `OPENSCAD`; without it 3 tests skip silently (fixed by N2).
- **Agents:** one item = one branch `agent/<id>-<slug>` = one PR; evidence and parallelism rules in §6.

## 1. Goal for the next 6 weeks

Rust is the only engine, proven by the synced 201-fixture suite and mutants in CI on Linux and macOS, with one
exit-code contract; then release v0.3.0 with JSON output. Everything else waits.

## 2. Milestones

### M0. Honest baseline (2026-12-04 … 12-08)

- [x] **N2 CI hygiene** (`c1fdbc7`, `688f03c`, `3dcaa00`; branch `agent/n2-ci-hygiene`) (merges R9, R10), one PR, `cargo fmt` in its own commit:
  - workspace `[lints]` + `clippy.toml` (`allow-unwrap-in-tests` etc.), drop the three `#![deny(...)]` attributes
    (audit §5.1); fix the 11 lib `unwrap`/`expect` sites; static regexes through one `static_regex` helper.
  - CI: `lint` job (fmt + clippy `-D warnings`), `msrv` job (1.98, `cargo check`), Linux `rust-cache` with
    `workspaces: scad-modeler/rust` (`ci.yml:22` lacks it), Linux tests `--release --no-fail-fast` (one build, not
    debug + release).
  - `SCAD_TEST_REQUIRE_TOOLS=1` makes tool-dependent tests fail instead of skip
    (`scad-check/tests/measurement_parity_cli.rs:55,150,250`).
  - Done when: fmt and clippy exit 0; `env -u OPENSCAD SCAD_TEST_REQUIRE_TOOLS=1 cargo test …` fails; second CI run
    with no changes restores the cache.
- [x] **N5 Panic hook** (`1c75a76`, branch `agent/n5-panic-hook`): panic → `CRASH: <location>` on stderr, exit 1 (today 101). Test via a hidden
  `SCAD_TEST_PANIC=1` branch.
- [x] **N6 Delete Windows code** (`a17ee76`, branch `claude/m0-n6-windows-3e7e34`): `windows_project_alias.rs` (all 7 `unsafe` blocks), `install-windows.ps1`,
  `package-release.ps1`, `.exe` branches, the `manifold3d` windows-gnu block, Windows README sections; then
  `unsafe_code = "forbid"`. Done when `rg -c '\bunsafe\b' scad-modeler/rust/crates` finds nothing.
- [ ] **R6 P60 bore gauge through the full depth** (another agent, branch `agent/r6-p60-bore-depth`): faceted Ø5
  `$fn=32` hole PASSes; `fits_seat_unchecked` mutant KILLED. Merge in M0.
- Owner decisions needed: §7 nr. 5, 7, 12.

### M1. Evidence base (12-09 … 12-19)

- [ ] **N1 Sync fixtures and mutant tables from `01c0132`** (merges R7). This repo has 131 fixtures vs 201, 32 vs 323
  semantic mutant lines, 42 vs 58 `mutants.tsv` lines; 26 shared fixtures differ. Copy with a SHA manifest; add the
  missing wrappers (`check_drawing`, `check_dynamics`, `check_fea`, `check_metal_dfm`, `check_step`). The 70 extra
  fixtures are the test for PRs #1–#11 (P61, P63, P67, P72, P74, P75). Done when `ls scad-modeler/tests/fixtures | wc -l`
  ≥ 201 and the manifest matches.
- [ ] **R3 Remaining Python helpers:** port `doctor` to Rust (4 `doctor_*` fixtures fail with exit 5 today); delete
  `markers`, `mesh_python`, `scad_tessellation`, `selftest`, `volume_formula` helpers if nothing calls them (Rust has
  `markers.rs`, `tessellation.rs`, `volume_formula.rs`).
- [ ] **N3 One exit-code contract** (merges R8): `ExitMap::STANDARD` (0/2/3/4/5) in `scad-core`; a table test over every
  subcommand. Today 46 `ExitMap`s: `fail: 1` ×3, `usage: 2` ×4, others; `("none", 0)` in 9 files; `main.rs:596`
  exit 2 for usage. Exceptions only in a listed table with a reason (target ≤ 5). Also decides the FEA-without-solver
  and `NaN` threshold cases. Depends on N1.
- [ ] **N4 One process runner:** `scad_core::proc::run(argv, cwd, timeout, cap_bytes)`; one `openscad_exe()`. Replace
  all 9 `Command::new` sites; 6 have no timeout today (`validate.rs:1105`, `validate.rs:1431`, `fasteners.rs:1033`,
  `behavior.rs:437`, `behavior.rs:478`, `check_rules.rs:315` `/bin/bash -c`). Timeout → exit 5. Defaults: render 300 s
  (`SCAD_RENDER_TIMEOUT_S`), `--version` 10 s, output cap 1 MiB. Done when `rg 'Command::new' crates --glob '!**/tests/**'`
  lists only `proc.rs`; a sleeping fake `OPENSCAD` gives exit 5 within the short limit.
- [ ] **R1 Fixture suite on Rust:** `SCAD_ENGINE=rust bash scad-modeler/tests/run_all.sh` green on Linux and macOS in CI,
  except entries in `tests/INTENDED_DIFFERENCES.md`. Partial baseline at 131 fixtures: 81 PASS / 24 FAIL of 105 run;
  several failures are stale expectations in this repo's copy (`expected exit 1, got 3`), not Rust bugs. Runs last in
  M1. Done when CI prints `Regression suite: N passed, 0 failed`.

### M2. Solid core (12-20 … 2027-01-05)

- [ ] **R2 Semantic mutants in CI:** extend the existing `tests/diff/rust_mutants.py` + `semantic_mutants_rust.tsv`
  (52 lines today) so every checker has ≥ 1 mutant; nightly CI job; 0 survivors. `cargo-mutants` only for the small
  crates (`scad-core`, `scad-mesh`, `scad-geom2d`).
- [ ] **R13 Fuzzing:** `cargo-fuzz` targets in this order: `stl_load`, `json_declarations` (`joints`, `contacts`,
  `drawing`, `stackup`), `step_import` last (M5). Done when an 8 h run per target has 0 crashes and every crash found
  is a regression test.
- [ ] **N7 Determinism:** test `validate_twice_is_byte_identical` (stdout + JSON without timestamps); clippy
  `iter_over_hash_type`; check `HashMap` iteration in `step.rs`, `scad-mesh/src/topology.rs`, `check_relations.rs`.
- [ ] **N8 f32 in booleans:** `scad-mesh/src/boolean.rs:17–28` converts to `f32` for Manifold. Document the bound and add
  a test: a 0.01 mm overlap at ~1000 mm coordinates is detected.
- [ ] **P85 Motion sweep between samples:** `motion_sweep.rs` checks only sampled angles (`step_deg`, default 2.0).
  Decided fix: conservative step bound with bisection. A rotating vertex moves at most `r_max·Δθ` between samples; if
  the clearance at both samples exceeds the summed bound, no clash is possible in between; otherwise bisect down to a
  minimum step, then exit 5 with the step needed. No new dependency (not `parry3d` nonlinear casting, which does not
  support every shape pair; an unsupported query must never become PASS). Fixtures: a blade
  thinner than one step → exit 3; bisection reaching the minimum → exit 5.
- [ ] **P81 Nut against the parts:** nut inside part material or without a seat passes → FAIL.
- [ ] **P78 Seat obstruction, rotated slab:** obstruction shrinks the inferred width into a PASS; rotated slab read as a
  feature → both FAIL / not a feature.
- [ ] **P65 One body registry:** `fasteners`, `strength`, `relations` ignore the missing-part list that collisions uses
  → all gates use one registry; same-bbox different geometry told apart by symmetric-difference volume.
- [ ] **P62 Full containment (fixtures only):** the logic exists (`motion_sweep.rs:1499`, `collisions.rs:344–346`); add
  fixtures for the static and the motion case.

### M3. Rust only, release v0.3.0 (01-06 … 01-14)

- [ ] **R5 Delete Python fallbacks:** `scripts/legacy/`, `py` and `diff` modes in `_engine.py`, `tests/diff/run_diff.py`
  and the parity corpus files; keep only `rust_mutants.py` and the mutant tables. Then split `scad-check/src/main.rs`
  (1782 lines; argparse emulation at `main.rs:635–1010`) into `cli/args.rs` + `cli/dispatch.rs`.
- [ ] **R14 JSON output v1:** `--format json` for `validate` first, schema `scad-modeler/contract/scad-check-v1.schema.json`
  (`schema`, `tool`, `command`, `verdict`, `exit_code`, `checks[]` with `id`, `part`, `measured`, `required`, `unit`,
  `parameter`, `what`, `fix`, `inputs[]` with sha256; audit §5.10). Additive changes only within v1. Text output is
  generated from the same data.
- [ ] **P83 Hint wording:** hints become structured fields (`part`, `measured`, `required`, `fix`) from R14; FAIL hints
  checked for part name and numbers (format idea from SimpleCADAPI error messages, no code taken).
- [ ] **P66 + P76 Validation record v2 and approval status** (one PR with R14's schema): missing hash = error; checker
  version per result; checksum state and human approval shown apart; no human action = "waiting"; changed spec voids
  approval. Model the record on the in-toto attestation statement (subjects = artefacts with sha256, predicate =
  checks); the signature proves origin and integrity, not that a check is correct.
- [ ] **P82 Examples vs joint-overlap rule:** solid pins need `max_overlap_mm3` with a derivation; every example
  validates. Release smoke test.
- [ ] **N12 One workspace version** `0.3.0`; `install.sh` reads the version from the binary, not the hard-coded
  `scad-check 0.2.0` (`install.sh:32`).
- [ ] **R4 Install path:** tag `v*` builds `scad-check` on `macos-latest` (arm64) and `ubuntu-latest` (x64) →
  `scad-check-<ver>-<target>.tar.gz` + `.sha256` → GitHub Release (reuse `package-linux.sh`, no cargo-dist yet).
  `install.sh` checks SHA256 and version. Done when `install.sh` in a clean dir + `validate --all` on `examples/`
  exits 0, and a corrupted archive makes `install.sh` fail.
- [ ] **R11 Docs:** rewrite `HANDOFF.md` and `parity/RUST_STATUS.md` for Linux + macOS, Rust as the only engine
  (`HANDOFF.md` still says "Python remains the default", the dispatcher already picks Rust).
- Entry: owner decision §7 nr. 2 settled.

## 3. Later (3–6 months)

| Milestone | Goal | Items | Exit criterion |
|---|---|---|---|
| M4 (Feb) | Short agent path | **P68** (skill runs took a median 37 commands / 17 min) with a measured four-mode experiment on Linux/macOS, then the routing change; JSON for all subcommands | command median per part ≤ 10 and ≤ 5 min (confirm the target after the first measurement) |
| M5 (Feb–Mar) | Accuracy at limits | **N10** `scad_core::tol` + `judge(measured, err, limit)` → PASS/FAIL/INCONCLUSIVE; **P64** mesh-resolution interval (ΔD = D(1 − cos(π/n)) already in `dimensions.rs:351,566`; exit 5 with the `$fn` needed); **P80** vents under 3.5 mm (WARN fdm / FAIL sla, sls); **N9** one `read_input(path, max)` + one `write_atomic`; R13 STEP target | `judge()` used by all dimension gates; `1e-N` literals outside `tol.rs` < 50 (142 today) |
| M6 (Mar) | Structure by measurement | **R12** `manifold-rust` 1-day spike (Manifold is called only in `scad-mesh/src/boolean.rs`; also compare `boolmesh`); **P84** render cache: unify the existing `behavior.rs:367–430` cache with the `validate` path, take includes from OpenSCAD `-d deps_file`; crate split if gated | `cargo build --timings` before/after attached |
| M7 (Apr) | Reference enclosure project | parametric electronics enclosure as a GenKit template + `examples/`; one FDM profile as a data file instead of constants in `printability.rs` | the three practical tests of the proposal (§17) implemented as fixtures |
| M8 (Apr–May) | FEA trust | **N11** FEA check set: cantilever deflection, bar tension, plate with a hole (stress concentration), thick cylinder under internal pressure (Lamé), first beam eigenfrequency, mesh convergence; method after NASA-STD-7009B (verification, sensitivity, uncertainty) | analytical references ≤ 2 % error with convergence evidence |
| M9 (May–Jun) | Read-only viewer | `egui` + `wgpu` app that reads JSON + STL and colours FAIL locations; computes nothing | opens a project, shows failures |

## 4. Gates for anything bigger

| Start X | only when Y |
|---|---|
| Viewer app | `--format json` schema unchanged 4 weeks and a release with binaries exists |
| Render / check cache (P84) | profiling shows render > 50 % of `validate --all` time, or `validate --all` > 10 s on a real assembly |
| Split `scad-checks` | clean build of `scad-checks` > 50 % of CI time, or optional features needed; then only `scad-step`, `scad-fea`, `scad-drawing` |
| Replace `manifold3d` (R12) | all tests green, `mesh_boolean.tsv` matches, CI build ≥ 30 % shorter, f64 API |
| FEA extensions, modal, thermal | N11 green on Linux and macOS; until then an FEA result cannot be PASS |
| Monte Carlo tolerances | `check_stackup.rs` has unit tests and a real deviation data source exists |
| SDF / voxel audit (CPU) | P65 and P85 closed and ≥ 3 real incidents that declarations missed |
| GPU | a CPU version exists and takes > 10 s on a real model; GPU only as a conservative prefilter, verdict on CPU f64 |
| Auto-repair | P68 measurement shows the agent fixes ≥ 80 % of FAILs from structured hints in ≤ 2 tries |
| Never in this product | parametric modeler, sketch constraints, B-rep modeling ops, CFD, topology optimization |

## 5. Engineering standard (summary; config and checks in audit §5)

- Lints: workspace `[lints]` (`clippy::all` warn, `unwrap_used`, `expect_used`, `panic`, `float_cmp`,
  `iter_over_hash_type`, `cast_possible_truncation`), `-D warnings` in CI, `unsafe_code = "forbid"` after N6.
- Errors: no `anyhow` in libraries; `thiserror` enums only where callers branch; every error maps to 2/3/4/5, never PASS.
- Numbers: `f64` everywhere except binary STL reading and the Manifold boundary; tolerances only in `scad_core::tol`;
  NaN/inf through one `finite_number()`.
- Determinism: output iterates `BTreeMap`/sorted data; fixed float formatting; time and randomness never in verdicts.
- Processes and files: only `proc::run` (argv, timeout, cap); only `write_atomic` / `read_input` with size limits.
- Tests: each checker ≥ 1 PASS, ≥ 1 FAIL, ≥ 1 INCONCLUSIVE/usage test; golden TSV for mesh ops; property tests for
  `scad-mesh`/`scad-geom2d`; mutants; fuzz; snapshot tests for `--help` and JSON after R5.
- CI: `lint`, `msrv`, `deny` (cargo-deny: permissive licences, advisories deny), `rust` (Linux), `macos`, nightly
  (mutants, fuzz). Branch protection on `main`. Pin one OpenSCAD version everywhere (CI `2026.06.04`, local
  `2026.10.11` today).
- New dependencies: own PR, registry checked (exists, licence, last release), `cargo deny check` green.

## 6. Agent playbook (audit §9)

- PR evidence: red → green output; killed mutant (or a deliberate violation that fails, for CI/lint gates); commands
  run with exit codes; what was not checked; `INTENDED_DIFFERENCES.md` entry if a fixture expectation changed.
- Hot files, one open PR at a time: `scad-checks/src/validate.rs`, `scad-check/src/main.rs`, `scad-core/src/lib.rs`,
  `scad-modeler/scripts/_engine.py`, `.github/workflows/ci.yml`, `Cargo.toml`, `Cargo.lock`. Repo-wide PRs (N2, N3, N4)
  only when no other PR is open; rebase all worktrees afterwards.
- Safe in parallel: separate `check_*.rs` P-items, fuzz targets, docs.
- Coordinate N1/R1 with the worktree `scad-rust-eq`, which was running the fixture suite during the audit.

## 7. Owner decisions (recommendations from audit §7)

| # | Decision | Recommendation |
|---|---|---|
| 1 | Positioning | mechanical verification and CI for code-generated CAD |
| 2 | Private owner decision | tracked outside the repo |
| 3 | Python reference repo | read-only, tag `python-reference-01c0132`, archive after M3 |
| 4 | Release channel | GitHub Releases + SHA256 + `install.sh`; not crates.io or Homebrew |
| 5 | "Nothing declared" | exit 2 NOT_CHECKED, shown in the coverage summary |
| 6 | Licence | MIT now; `MIT OR Apache-2.0` before v0.3.0 if nr. 2 is clear |
| 7 | Windows code | delete now (N6) |
| 8 | FEA status | no PASS until N11; at most "INFO, unverified solver" |
| 9 | Viewer app | yes, M9, read-only |
| 10 | GPU | no, until a > 10 s CPU measurement |
| 11 | `manifold-rust` | 1-day spike in M6 |
| 12 | Branch policy | merge `agent/frozen-python-parity` into `main` after M0; agents branch from `main`; branch protection |
| 13 | Parametric modeler | no; enclosure as a reference project (M7) |
| 14 | `SCAD_ENGINE=diff` and parity corpus | delete with R5 |

## Backlog (not scheduled)

- **P57** Drawings rest: parity with the Python drawing fixtures (the 5 drawing fixtures arrive with N1).
- **P79** Bevel undercut: WARN when z/cosγ < 2/sin²α (17.1 at 20°); fixture with a 12-tooth bevel.
- **3MF input:** STL carries no units; 3MF does (the installed OpenSCAD exports 3MF). Consider after R14, with a
  fixture showing a unit mismatch caught.
- **Public Mechanical Verification Benchmark:** a set of reference projects (bearing housing, gearbox, four-bar,
  bolted enclosure, 100-part assembly) for comparing agents, alongside CADGenBench (`huggingface/cadgenbench`,
  Apache-2.0); ties into the P68 measurement.
- **P31** Creep / relaxation: dropped from the queue until a cited per-material data source exists (kept in the vision
  note).

## Done

- [x] macOS test temp-dir collisions: `scad_core::unique_suffix()` (`e0dbf4e`); macOS CI job added.
- [x] Windows CI job removed (`aca99de`).
- [x] Plan audit (the 2026-12-03 plan audit (kept outside the repo)).
