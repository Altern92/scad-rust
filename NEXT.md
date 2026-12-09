# NEXT — scad-rust work queue (as of 2026-12-06)

This file is the single list of open work. Each item is closed in the commit that finishes it.

**Direction (replanned 2026-12-05).** scad-rust is an evidence engine for engineering designs, not a CAD editor. The
order is: make the existing verdicts hard to fool (v1.0.x), give every check one shared model of parts, requirements
and evidence (v1.1), make that usable by AI agents and CI (v1.2), then add new physics and standards on top
(v1.3 and later). A version starts only when the one before it has its gate items closed. This file holds only
concrete, finishable work up to v1.2; the longer direction (v1.3+, ideas, entry gates) is in `VISION.md`.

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
- **Independent evidence (common-cause rule).** When one AI writes the model, its requirements, the expected values and
  the tests, all can share one wrong assumption. A reference value must come from a source the model's author did not
  produce: a human-approved requirement, an analytic formula, an independent library or solver, an external reference
  model, a manufacturer datasheet or a measurement. Part of the benchmark stays hidden from agents that change the
  checkers.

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

## Work bundles (2026-12-05)

Open items are implemented in bundles: one branch, one PR and one CI run per bundle, one commit and one test per item
inside it. Items that change a FAIL into a PASS still get a regression test that fails on the old code. Each item
below carries its bundle letter.

| Bundle | Items | Why together | Order |
| --- | --- | --- | --- |
| **A** verifier tests | H5, H4, benchmark grows, R2 residual/rest | tests and `bench/` cases only; code changes only for bugs they find | now |
| **B** cache attacks | H3 | render/verdict cache code | now, parallel to A |
| **C** small checker fixes | P79, P82, P83 | small, independent | now, parallel to A |
| **D** engineering core | P65, units and frames in types | units go in checker by checker while P65 touches them | after A–C; first in v1.1 |
| **E** evidence and output | P64, P66 + evidence classes, formula registry, result schema, stable CLI/API (v1.2) | the result schema is the JSON form of the Validation Record v2 | after D |
| **F** requirements and gates | project tests, coverage matrix, P76, release gate | one chain over the same requirement records | after E |
| **G** agent interface | MCP, parametric diagnostics, P68 | agent-facing; uses the E schema | after E, parallel to F |
| **H** reference cases | reference projects, external benchmark subset | same `bench/` layout | after A |
| **I** incremental validation | geometric diff + dependency graph | large and self-contained | v1.2 |
| **J** independent validator | sandboxed validator and receipts | security boundary | v1.2 |

R10 and R12 stay separate (measurement, throwaway spike).

## 3. v1.0.x — make the existing verdicts hard to fool

Gate to leave v1.0.x: the "hardening" items below are closed and the planted-defect benchmark catches every planted
defect with no false alarm on the clean controls.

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

- [x] **H1 Validated numbers at the input boundary** (PR #15, 2026-12-05: `scad_core::num`, 28 CLI flags with a
  clap `value_parser`, fixture `h1_number_boundary` fails on the old binary; open: fastener mount `min` integer, overflow
  in SCAD marker comments, `null` keeps its default meaning in three fields) — one parser layer used by every JSON/CLI reader, instead of the
  per-checker `NaN` guards added in the adversarial review. Two steps kept apart: *syntactic* (a finite number of the
  right JSON type) for every field, then *physical* range per field (`PositiveF64` for a diameter, `Angle0To90` for an
  overhang; a signed offset or position may be negative). Done when: `grep` finds no raw `as_f64()` on user input
  outside that layer; the leftover metal fields (`kd`, `tau_*`, `load_min_N`, `reliability`) are covered; one fixture
  per reader feeds `NaN`, `inf`, a wrong JSON type and an out-of-range value and gets exit 4, and a valid negative
  offset still passes.
- [x] **H2 Property and fuzz tests** (PR #21, 2026-12-05: proptest on STL, `limits.lock`, `joints.json`, motion sweep;
  found and fixed a false PASS on an overflowing driver pose; `cargo-fuzz` left as an optional local job) — `proptest` (stable Rust) on the parsers and the geometry entry points
  (STL reader, `limits.lock`, `joints.json`, motion paths): no panic, no exit 1, no PASS on non-finite input.
  `cargo-fuzz` needs nightly, so it runs as an optional local or scheduled job, not in the merge gate.
- [x] `[A]` **H5 Metamorphic tests** (PR #27, 2026-12-05: `tests/metamorphic.rs`; found a false PASS: overlap depth read ~0
  on a rotated assembly, now at least the overlap piece's mean thickness 2V/A) — relations that must hold without a known exact answer, each within a stated tolerance:
  moving or rotating the whole assembly does not change collisions or pair distances; swapping bodies A and B does not
  change the collision verdict; reordering triangles does not change volume or topology; scaling by k scales volume by
  k³; raising `$fn` on a cylinder moves the measured diameter toward the analytic value; an unrelated extra body does
  not change an existing pair's distance; in linear FEA, doubling the load doubles the deflection and reversing it
  flips the sign. Done when each relation is a test on at least one real fixture and a mutant that breaks it is caught.
- [x] **H6 Licence audit** (PR #19, 2026-12-05: `deny.toml`, `docs/licences.md`; three RustSec advisories removed by
  dropping truck-meshalgo's unused `vtk` feature) — `cargo deny check` (licences, advisories, sources) in CI; a list of C/C++ libraries and
  external programs (Manifold, OCCT under `--features occt`, OpenSCAD, Gmsh) with their licences, per feature set, for
  what the release archives actually ship. A technical inventory, not legal advice.
- [x] `[B]` **H3 Cache and dependency attacks** (PR #23, 2026-12-05: six `cache_attack_*` fixtures, four fail on the old
  binary; keys hash the OpenSCAD binary, `-D` values length-prefixed, fasteners keyed by content) — tests that the render/verdict cache cannot serve a stale PASS:
  edited `use<>` chain, swapped library under the same path, changed `-D` value, changed OpenSCAD binary, clock skew,
  truncated cache entry. Each attack ends in a cache miss or exit 2/5, never a reused PASS.
- [ ] `[A]` **H4 False-PASS mutants are mandatory** (partly done, PR #27: check_limits closed; collisions 2 open; fasteners
  57, motion_sweep 81 and part of printability not re-run after a session restart; table in `bench/H4_MUTANTS.md`) — among the R2 survivors, every mutant that can turn a FAIL into a PASS
  (verdict comparisons, limits, early returns in collisions, motion-sweep, fasteners, printability drain, check-limits)
  is killed by a test or written down as equivalent with a reason. The other survivors stay optional (below).
- [x] `[A]` **Benchmark grows** (PR #27, 2026-12-05: 10 confirmed false PASSes + 6 controls, 45/45 caught, 0/15 false
  alarms; hidden set 5 defects + 4 controls outside the repo; also fixed attachment on a tilted plain fin) — every confirmed false PASS (adversarial review, user incident) becomes a planted defect in
  `bench/`; the gate is "all planted defects caught, no false alarm on the clean controls", not a fixed 35/35. Some
  planted defects are kept outside the repository (hidden set) and run before a release, so checker changes cannot be
  tuned to the known cases.
- [ ] **Open from the adversarial review** — a cavity behind a neck narrower than 3.5 mm (closed T-slot, captive
  pocket) is now flagged: calibrate on real parts; motion-sweep declared contacts do not apply the 25 % swallowed-part
  rule (moved to `VISION.md`, v1.3).

**Optional (only if time is left before v1.1):**

- [ ] `[A]` **R2 residual** — sampled survivors: 108 of 150 now killed (2026-12-04, second pass: depth gauge, mount and
  covered-hole, clearance bands, Jacobi signs, seat inference). 42 left: ~25 are `<`/`<=` edges on continuous sampled
  values or unreachable guards (practically equivalent), ~11 in `motion_sweep::gear_axes`/`run_one` need gear-pair
  fixtures, the rest need OpenSCAD renders or faceted-bore profiles. The unsampled ~1700 missed mutants are unexamined. Kill them with end-to-end tests that pin printed numbers at threshold edges (pattern:
  `dimensions::tests::tolerance_gate_pins_shorter_longer_offset_and_minkowski_bounds`).
- [ ] `[A]` **R2 rest** — mutants for the remaining checkers.

## 4. v1.1 — one verification core

Everything later builds on this. Gate: every existing checker reads parts from the registry, every result lands in a
Validation Record v2, and the coverage matrix shows unverified requirements as unverified.

- [x] `[D]` **P65 Engineering model (body registry, extended)** (done in v1.1.0: D12 proven on a case-sensitive file system in PR #72, validate builds the model once (PR #50); Requirement lives in `requirements.rs`, Evidence is the Validation Record; Feature and Material types moved to v1.2 (no checker needs them yet); first; mostly done in PR #29, 2026-12-05: Part, Instance,
  Body, Joint, Scenario with stable IDs, one name rule, dangling declarations, symmetric-difference `same_geometry`;
  eight checkers resolve names through it. Open: D12, validate builds the model once and behavior/dynamics/drawing use
  it, to be proven on a case-sensitive file system; Feature, Material, Requirement, Evidence types wait for bundle E) — one in-memory model with stable IDs for Body, Part,
  Instance, Feature, Material, Joint, LoadCase, Requirement and Evidence. Fasteners, strength, relations and collisions
  use the same part list; same bbox but different geometry told apart by symmetric-difference volume. The existing
  JSON declarations (`joints.json`, `limits.lock`, `attachments.json`, `behavior.json`, load files) are imported into
  it; their formats do not change in this step. No new physics here. Load cases are modelled as a general `Scenario`
  (operating state: loads, temperature, motion range, assembly/maintenance state) so later checks need no new type.
- [x] `[H]` **Reference projects** (v1.1 part done: three projects run in ci-full; keeps growing with every version; start now, grow with every version; first three in PR #31, 2026-12-05: plate,
  enclosure with lid, gear_reduction, 13 cases, `bench/reference/run.sh` runs in ci-full since PR #32) — in `bench/reference/`: the existing
  `examples/gear_reduction` plus a parametric plate and an electronics enclosure with lid, each with a correct version,
  deliberately broken variants, independently computed reference values and the expected verdict per check. Every
  later feature adds or extends a reference project; a separate repository only if size demands it.
- [x] `[D]` **Units and frames in types** (done in v1.1.0: strength boundary PR #56, motion_sweep boundary PR #64; types done in PR #29: `Length`, `Angle`, `Force`, `Stress`, `Point<World|PartLocal>`,
  `Pose`; used in check_relations; strength and motion_sweep still read plain f64 at the boundary) — `Length`, `Angle`, `Force`, `Stress`, ... as newtypes at the model boundary,
  introduced checker by checker while P65 touches them; mm and N stay the stored units. Points carry their frame
  (part-local vs assembly/world, with an explicit transform) so a local coordinate cannot be compared with a world one.
  Inner geometry and solver loops keep plain `f64`.
- [x] `[F]` **Project tests** (done in v1.1.0: coaxial PR #58, motion range PR #62, parameter-effect direction PR #69; PR #35: `scad_tests.json` + `schema/tests.schema.json`, `scad-check test`; selectors point at
  existing check records — whole check, joint ID or part pair; coaxial, motion range and parameter-effect direction are
  still open and count as UNVERIFIED) — `scad-check test <file>`: a small declarative file in which a human or agent composes the
  existing checks for one project (`min_clearance` between named bodies, `coaxial`, motion range, max deflection,
  expected direction of a parameter's effect), each with a requirement ID. Each requirement says what is required, when
  it applies, which features it selects and any documented exception (the Requirement–Applicability–Selection–Exception
  structure from Lee et al. 2026). No shell commands, no file writes, and the test file cannot change locked limits.
  It is the input of the coverage matrix below. Idea from CADTests (Mallis et al. 2026), which uses mutation score to
  judge test suites, as R2 does here.
- [x] `[E]` **Formula registry** (done in v1.1.0: 48 entries; metal/gear/bolt/weld PR #75, geometry/collision/mesh PR #78, inventory per checker PR #74; each reference/negative test runs the checker's own code; seeded in PR #33: 13 IDs; sources checked in PR #41: 10 verified, 3 secondary;
  `source_status`/`source_url` enforced by the registry test; BOLT-010 now takes the smaller of the H28 and NASA
  RP-1228 capacities, PR #43; open: entries for the formulas of the remaining checkers) — every calculation that can change a verdict has an ID from
  [`docs/formulas.md`](docs/formulas.md) and a machine-readable entry (`formulas/<ID>.toml`: equation, source with
  edition and clause, assumptions, validity domain, units, reference test, negative test). A checker that uses a
  formula without a registry entry, or an entry without a passing reference test, fails CI. Coefficients come from a
  cited source, never from an agent. Start with the formulas the current checkers already use (first step: list them
  from the code); the rest enter with the feature that needs them. Background and sources:
  [`docs/literature-review.md`](docs/literature-review.md).
- [x] `[E]` **P64 Measurement uncertainty (was: mesh-resolution interval)** (done in v1.1.0: intervals in the records of the measuring checkers; collisions exact for the STL (zero-width proven, PR #77), fasteners and behavior empirical over sampled poses/points (PRs #76, #71); check-fits done in PR #33: `--meas-tol`
  widening and facet-less clearance now INCONCLUSIVE; other checkers open) — every measured value carries an interval
  (facet error from `$fn`, voxel pitch, sampling step). An interval that straddles the limit gives exit 5 and names what
  would resolve it (the `$fn`, pitch or step needed). Each interval is marked *proven bound* (e.g. chord error of a
  known `$fn`) or *empirical estimate*; only a proven bound may support a PASS close to a limit.
- [x] `[E]` **P66 Validation Record v2** (done in v1.1.0: native records from every measuring checker (last: collisions #77, fasteners #76, behavior #71, printability fix #79); declaration-only checks such as joints keep validate's synthesized UNKNOWN/HEURISTIC record, which is honest because nothing is measured; `scad_core::record` in PR #33; records from check-fits, strength analytic,
  validate; other checkers emit synthesized UNKNOWN/HEURISTIC records) — per result: checker version, input geometry hash, OpenSCAD version, `libs.lock`
  hash, environment, measured value with its uncertainty, limit, verdict. A missing hash is an error. Schema
  documented and versioned. Each result also states its **evidence class**, kept apart from the verdict: `PROVEN`
  (holds in a stated mathematical model), `BOUNDED` (measured with a proven error bound), `MEASURED`, `SIMULATED`,
  `SAMPLED` (finite set of poses or points), `ESTIMATED` (simplified engineering model), `HEURISTIC` (a sign of a likely
  problem), `UNKNOWN`; plus its severity, applicability and the assumptions used (rigid bodies, nominal temperature).
  FEA results report code verification, solution verification, validation and uncertainty separately
  (NASA-STD-7009B); a FEA PASS does not claim all four. A release profile can require a minimum evidence class per
  requirement. Each result also lists what it was **derived from** (geometry artifact hash, solver, material source,
  requirement source); two results count as independent evidence only if they share none of these.
  Geometry that was repaired or healed on import is a new artifact with its own hash, never the original: a PASS that
  needed repair is INCONCLUSIVE unless the profile allows that repair class with a measured maximum deviation.
- [x] `[F]` **Requirement coverage matrix** (PR #35; records read from the signed receipt, all-PASS prints `PROPOSED_COMPLETE`) — `scad-check coverage`: each requirement → the checks that ran on it → verdict.
  A requirement with no check is listed as unverified, and the overall result can never be PASS while one is.
- [x] `[F]` **P76 Approval status** (PR #35: `scad-check approval status|approve`, `requirements.lock`, stop hook checks it) — checksum state and human approval shown apart; a changed spec, geometry hash or
  checker version voids approval.
- [x] `[F]` **Release gate** (PR #35; only it prints `RELEASE_STATUS: COMPLETE`) — `scad-check release-gate --profile <name>`: fail-closed (any FAIL, INCONCLUSIVE, not checked
  or unapproved required item blocks). The agent `stop_gate` hook stays fail-open; the two are documented apart.
  Note in the docs: HMAC receipts are not independent proof while the agent runs with the same OS rights as the
  checker; independent proof is the sandboxed validator (v1.2). An agent can only report `PROPOSED_COMPLETE`;
  `COMPLETE` is issued by the release gate when the coverage matrix is closed.
- [x] `[C]` **P79 Bevel undercut** — WARN when z/cosγ < 2/sin²α; fixture with a 12-tooth bevel. (PR #24)
- [x] `[C]` **P82 Examples vs joint-overlap rule** — every example validates; `max_overlap_mm3` values derived. (PR #24)
- [x] `[C]` **P83 Hint wording** — each FAIL hint names the part, measured vs required value, and how to fix. (PR #24, 33 messages)

## 5. v1.2 — AI agents and CI

- [x] `[E]` **Result schema** (done: PR #83, schema 1.0 for every command via `--result-json`, compatibility test; minor versions add optional fields only; first; v0.1 in PR #33: `scad-modeler/schema/result.schema.json`, hidden `--result-json`,
  compatibility test; not frozen) — one stable JSON result format (from the Validation Record v2) for every command,
  with a schema file and a compatibility test; `CHECK_RESULT` lines stay for humans.
- [x] `[G]` **MCP interface** (done: PR #37 tools validate, measure, check_rules, emit_part; PR #49 coverage tool (G9); undeclared arguments refused, no tool approves, signs or changes limits, input text returned only under `untrusted`; PR #37: `scad-check mcp`, tools validate, measure, check_rules, emit_part; child process
  per call with timeout and a throwaway receipt key; open: `coverage` tool, G9) — `scad-check mcp` over stdio with JSON schemas for validate, measure, emit-part, check-rules,
  coverage; returns the result schema above, no free-text parsing. Tool annotations (`readOnlyHint`,
  `destructiveHint`) are hints, not access control: the server itself refuses to change acceptance limits, approve
  exceptions or sign evidence. Text from inputs (part names, comments, PMI, BOM, file contents) comes back only in
  fields marked untrusted data, never as instructions or free-text hints.
- [x] `[G]` **Parametric diagnostics** (done: PR #86 measures the gain of a failing fit from two re-renders of its parameter, made the same way; PR #37: check-fits `param`/`gain` and check-sensitivity records; allowed range
  only from a declared gain (ESTIMATED); range by re-rendering still open) — a FAIL in the result schema names the parameter that controls it, its allowed range
  and the parts that depend on it (from `check_sensitivity` and the P65 model). This is the input a later automatic
  repair needs (`VISION.md`, v1.3).
- [x] `[J]` **Sandboxed validator** (done in v1.2.0: image, run script, limits and trust chain in PR #87, tested on OrbStack arm64: no network, no compilers, non-root, read-only project, signed receipt verifies and a tampered one fails; complexity budget in PR #91, measured from OpenSCAD's CSG export, checked by validate before rendering; over budget is INCONCLUSIVE with validate's exit 2 (validate maps every INCONCLUSIVE to 2 and uses 5 for usage), not exit 5 as first written; was: Docker validator) — test-only image with scad-check, OpenSCAD, pinned BOSL2, Gmsh;
  no network, CPU/RAM/process limits, read-only inputs and tools with one isolated writable scratch directory. The
  signing key lives only inside the validator and is never readable by the agent; the trust chain (who holds the key,
  how a receipt is checked) is documented. Its receipts are the independent proof the release gate can require.
  Before rendering, inputs are checked against a **complexity budget** (triangles, CSG depth, components, boolean
  operations, motion samples, parser nesting); over budget is exit 5 with the limit named, not a timeout.
- [x] `[I]` **Incremental validation with geometric diff** (v1.2.0: step 1 in PR #84, per-check input hashes and a `--since --plan` rerun plan with a soundness test against full runs; `scad-check diff` exists; step 2, actually skipping unchanged checks, moved to v1.3) — `scad-check diff A B`: added/removed material, changed holes,
  mass, inertia and part positions between two versions; a dependency graph from inputs (files, `-D` values,
  libraries, diff) to checks, so a change reruns only what depends on it; correctness is checked against a full run
  (A/B instrument).
- [x] `[E]` **Stable CLI/API** (done: PR #85, `schema/cli-surface.json` snapshot of commands, flags and exit maps; the test rejects breaking and unrecorded additive changes) — commands, exit codes and the result schema frozen under semver; breaking changes only in a
  major version.
- [x] `[H]` **External benchmark subset** (PR #40, 2026-12-05: `bench/external/`, 98 cases from Thingi10K, CADTestBench,
  CADEngBench; BenchCAD only via CADEngBench (no STL/STEP); runs in ci-full; found a false PASS in check-printability
  on mis-oriented closed meshes, fixed; open: import-step false FAIL on 4 valid STEP files) — a few dozen cases taken from public sets, each with its source, licence and an
  independently known expected result: CADEngBench (parametric edits, joints, CalculiX FEA), CADTestBench (executable
  requirement tests), BenchCAD (106 industrial part families, CC-BY-4.0), Thingi10K (broken meshes: no panic, no false
  PASS). These sets are Python/CadQuery-based, so only exported STL/STEP files and expected results come in, never
  Python. Large sets run on a schedule, not in the merge gate.
- [x] **R10 CI time** (PR #38: ci-fast 2 min with nextest; three slow drain tests run nightly and in ci-full) — measured 2026-12-05 (`docs/ci-policy.md` §6): cache over the 10 GB limit evicted main's
  caches; fixed in PR #20 (tiered CI, caches saved on main only). Open: measure how much of the compile is Manifold.
- [x] **R12 Spike: pure-Rust Manifold** (done, PR #82: decision is not to switch. Manifold C++ stays a mandatory dependency, so build time is the same (29 s both, measured) and install does not get simpler; the pure-Rust backend stays behind the `manifold-rust` feature) (`larsbrubaker/manifold-rust`) — switch only if all tests pass,
  `mesh_boolean.tsv` matches, and CI or install gets measurably simpler; map its `NotClosed`/`Cancelled` errors to
  FAIL/INCONCLUSIVE, never PASS.
- [x] `[G]` **P68 Short path for one part** — done: baseline PR #37, short SKILL.md router PR #49 with `skill_commands.rs` checking every named command against `scad-check --help`; measure first (measured in PR #37, `bench/2026-12-05/p68-baseline.json`: 7 part-task runs, median 33 tool calls,
  10 Bash, 166 s; the earlier "37 commands / 17 min" had no source), then a short
  `SKILL.md` router with a reading budget and a CI test that every command it names exists in `scad-check --help`.

## 6. Carried over (v1.7.0 released 2026-12-09; open items below belong to v1.8, scope and per-item decisions in `docs/roadmap-v2.md`)

- [ ] `[I]` **Incremental validation step 2: skip unchanged checks** (moved from v1.2, then to v1.4, then to v1.5, then to v1.6, then to v1.7, then to v1.8, 2026-12-09; the render cache part landed in v1.3, #110) — validate computes
  every check eagerly with shared mutable state (21 call sites), so skipping needs a runner refactor. Measured value today
  is low: `examples/gear_reduction` full validate takes 4.6–4.9 s on the Mac mini, dominated by renders, and the render
  cache is off for every BOSL2 project: cache keys resolve `include <...>` only next to the including file, and even
  with OpenSCAD-style resolution BOSL2 code calls `text()`/`rands()`, which `has_dynamic_render_input` treats as
  uncacheable. Do it together with a render-cache policy for pinned libraries (hash the resolved library files; decide
  whether calls inside library code that the model never reaches may stay cacheable). Branch
  `agent/38-incremental-skip` has a reuse-decision function and tests.
- [ ] `[D]` **P65 Feature model type** (Material part done: `MaterialId` and `Part.material`, #172) (moved from v1.1 to v1.2, then to v1.3, then to v1.4 with the materials database, then to v1.5, then to v1.6, then to v1.7, then to v1.8, 2026-12-09) — add them when the first checker
  needs a feature or material ID (e.g. material-aware strength); not before. The trigger is now close: thermal cases
  look up a material profile by its string id (#164), and STEP material/density (task 82b) will need the same id.
- [x] `[E]` **Joint contact records** (from v1.1 task 18; done in v1.3, #108) — validate's joints check is a declaration graph;
  mesh contact distances exist only in `check-joints --geometry` (`contact_geometry`). If validate starts running
  it, emit MEASURED records with intervals there.

- [ ] `[D]` **quiddity as hole oracle: next measurements** (spike done, #183, `bench/quiddity-spike/REPORT.md`) —
  60/60 generated through holes, 0 FP. Not measured: blind holes, fillets, chamfers, patterns; NIST is unscored
  because `import-step --json` gives PMI counts, not per-callout hole size and position. Wire it into a check only
  after per-callout truth exists and blind holes are measured; until then it stays a bench script.

- [x] **Windows support (after the v1.5.0 release, decided 2026-12-07; steps 1-4 done 2026-12-08)** — the Windows CI job was dropped on
  2026-12-03 (`aca99de`); earlier native Windows builds passed gear, STEP and drawing checks
  (`.planning/upstream-parity/progress.md`), but nothing tests Windows today. Steps: (1) bring back a `windows-latest`
  CI job and count failures; (2) replace Unix-only code (`cfg(unix)`/`std::os::unix`, mainly process groups and
  timeouts in `scad-checks/src/process.rs`); (3) a Windows install path (release `.zip` with `scad-check.exe` plus a
  PowerShell installer instead of `install.sh`); (4) Windows in Full CI before any tag. OCCT on Windows may stay out
  at first. Estimate only after step 1.
  **Step 1 result (2026-12-08, draft PR probe `agent/windows-probe`, run 47948141416):** without the fixes below the
  workspace did not build on Windows (`mcp.rs` used `process_group`/`CommandExt` ungated). After them: 827 tests run,
  823 pass, 4 fail (no OpenSCAD on the runner; MCP stdio tests and 3 unreadable-file tests are `cfg(unix)`).
  Fixed on main (`agent/windows-step2a`): `.gitattributes` checks text out with LF (5 failures were CRLF: `include_str!`
  data and `replace("...\n")` in tests); MCP spawns a process group only on Unix (off Unix a timeout kills the direct
  child only; OpenSCAD grandchild may survive). Left for step 2: `behavior_records_cli` (evidence `path` is not
  `build/behavior/evidence/...` on Windows, likely `\` separators in records: a real bug); `check_rules` custom-gate
  tests (bash gates); `scad-mesh` `golden_section` needs an OpenSCAD skip; MCP stdio tests use shell stubs. Estimate:
  step 2 is small (about one Codex task), steps 3-4 one more.
  **Step 2 done (2026-12-08, #189):** record geometry paths are `/`-separated on every OS (`scad_core::record::geometry_path`;
  absolute Unix paths unchanged); bash-gate tests `cfg(unix)`; `golden_section` skips without OpenSCAD (fails with
  `SCAD_TEST_REQUIRE_TOOLS=1`). Probe run 47956814764: 827/827 pass on windows-latest (no OpenSCAD; MCP stdio and
  Unix-permission tests excluded). Next: step 3 (Windows release zip + PowerShell installer), step 4 (Windows job in Full CI).
  **Steps 3-4 done (2026-12-08):** Full CI has a `windows` job (Clippy, workspace tests, installer version sync, zip
  packaged and installed with Windows PowerShell 5.1, second install without -Replace refused) and `mark-verified`
  needs it (#193, #195; first green Full CI with Windows: run 47965602775). `install.ps1` + `windows-x64` zip in
  release.yml (#195). Still open: no OpenSCAD on the Windows runner (tools tests skip); bash helper scripts need Git
  Bash/WSL; MCP timeout kills the direct child only (Job Object later); the release workflow's Windows build is
  exercised first at the v1.6 tag.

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
