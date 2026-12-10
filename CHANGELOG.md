# Changelog

## Unreleased (1.8)

- **Timings:** `validate` adds `timings` to the result JSON and text output: per gate `wall_s` (time since the previous
  gate) and `render_s` (summed OpenSCAD process seconds, counted at the process runner so pre-renders, the CSG budget
  export and behavior renders are included). Records, verdicts, cache keys and the receipt signature do not depend on
  them; result schema 1.3 (#215).
- **Wear:** `check-wear` and the `wear` gate check bearing PV against a cited limit and Archard depth
  h = K·p·v·t inside the tested window (`materials/wear.toml`: igus G, RTP 800 POM vs 1018 steel). A source without a
  stated test temperature is taken as 23 C, so a hotter declaration is INCONCLUSIVE; records carry the sha256 of the
  material table (#216).
- **Mutation testing (H4):** every FAIL->PASS mutant left by cargo-mutants in `motion_sweep` (243) and `fasteners`
  (175) is now killed by a test or fixture or listed as equivalent with its reason in `bench/H4_MUTANTS.md`;
  `bench/h4_mutants.sh` and `bench/h4_rerun_missed.sh` reproduce the passes (#217, #218).

## 1.7.0 — 2026-12-09

- **Fatigue life:** `check-metal-strength` gains a `fatigue_life` case: Basquin S-N life (Shigley 10th ed. Eqs.
  6-13 to 6-16, f from the explicit curve or 0.9 for Sut <= 482 MPa) and Palmgren-Miner damage over a declared duty
  cycle, naming the most damaging block. Below Se the default is the Haibach knee (k2 = 2k-1) when some block exceeds
  Se; an explicit S-N curve continues below Se and says so. Aluminium needs only the explicit curve; torsion is
  rejected (#206, #207). Torsional endurance now uses kc = 1 because von Mises already carries the shear, which makes
  torsion results about 1.7x less conservative than 1.6.
- **Independent comparison:** `compare --result --reference --spec` compares MEASURED records with a CSV reference or
  a real CalculiX `.dat` (S, U, RF totals, eigenfrequencies, with `ip_vm_max` / `nodal_u_norm_max` reductions) in the
  ASME V&V 20 form E = S - D, U_val = k·sqrt(u_num² + u_input² + u_D²). PASS when |E| + U <= tolerance, FAIL when
  |E| - U > tolerance, otherwise INCONCLUSIVE (exit 5); the standard itself sets no pass rule. A `.dat` needs
  `--ccx-units N-mm-s`; reduction mismatches are usage errors (#208).
- **Design variants:** `validate --define NAME=VALUE` (repeatable, literal-checked) reaches every OpenSCAD call,
  including the CSG budget export, and is part of the render cache key. `variants --grid` validates a factorial grid
  (with `max_variants`) and buckets each variant PASS / REJECTED (any FAIL, first blocking check named) /
  PROVISIONAL; exit 0 when any variant passes, 3 when none does, 4 for usage. Variants run one after another (#209).
- **Service access:** `check-service-access` reads `maintenance.json` and sweeps each declared tool (and hand envelope)
  along straight approach paths against the positioned parts: the full tool against every other part, the tool minus
  its declared contact tip against the target. Clearance is proven per interval with min(d) - spacing/2 - eps; PASS
  records carry that bound. Optional actuation envelopes are checked at the target pose. A removed part without its own
  removal path is INCONCLUSIVE. No path planning or ergonomic compliance is implied (#210).

## 1.6.0 — 2026-12-08

- **Manufacturing profiles as versioned data:** `scad-modeler/profiles/manufacturing.toml` holds `fdm_generic`,
  `sla_generic` and `sls_generic` (values equal the 1.5 constants); `check-printability --profile <id>` and
  `--profile-file` select one, `--process` maps to `<process>_generic`, explicit flags override profile values, output
  starts with `PROFILE <id> <version>` and records name the profile. A bad profile file is exit 4. (#187)
- **Windows groundwork:** `.gitattributes` checks text out with LF; the MCP server uses a process group only on Unix
  (#188). Record geometry paths are `/`-separated on every OS; the test suite passes on windows-latest (827/827) (#189).
- **Windows install and CI:** `install.ps1` (Windows PowerShell 5.1) and a `windows-x64` release zip; Full CI runs
  a Windows job (Clippy, tests, zip install smoke test) and tags need it green (#192, #193, #195).
- **Print orientation search:** `orient-print` renders the part in candidate build orientations, measures overhang
  area, bridges and bed footprint with the same code as `check-printability`, and ranks them; one ADVISORY record per
  candidate; exit 0 only when the best candidate PASSes, 2 when it is unverified (#197).
- **G-code gate:** `check-gcode` reads sliced G-code (Bambu/Orca/Prusa comments, absolute and relative E) and checks
  support extrusion, the longest single bridge move and the first layer against the manufacturing profile (optional
  `support_allowed` key); `--stl` also checks the first-layer footprint. No type comments is exit 2, never PASS.
  Tested on hand-written fixtures only, not yet on real slicer output (#199).
- **3D diagnostic viewer:** `view --result <result.json> --out viewer.html` writes one self-contained offline HTML
  page (inline WebGL, no external scripts) with the meshes and records embedded; parts with a FAIL record are red,
  NOT CHECKED/stale amber; records gain an optional `location` bbox (collision overlap, printability overhang faces)
  drawn as a box. Geometry with a changed sha256 is STALE, paths outside `--root` are not read; exit 2 when any
  geometry was not loaded. The viewer computes no verdicts (#201).

## 1.5.0 — 2026-12-07

- **STEP export from meshes is faceted and says so:** `export-step --stl` requires `--deviation-mm`, writes the
  declared chordal deviation and CAx-IF geometric validation properties (volume, area, centroid) attached to the
  product shape with mm-based units; `import-step` re-checks them (#169).
- **STEP material and density:** `import-step --json` reports the MATERIAL_DESIGNATION name, density in kg/m^3 (only
  for a mass^1·length^-3 unit with known SI prefixes) and the `materials.toml` id when the name matches; `MaterialId`
  and `Part.material` in `scad_core::model` (#172).
- **STEP units and GVP:** the length unit comes from the geometric contexts, so a metre unit used only in a property
  no longer marks a mm file as non-mm; inch/metre GVP are scaled to mm; one product with several solids is checked as
  a whole (#173). GVP are read with an entity scanner, so NIST AP242 files that ruststep cannot parse are checked
  through OCCT; NIST ctc_01 volume, area and centroid PASS (#175).
- **Orthotropic thermal expansion** works: CalculiX needs an orthotropic `*ELASTIC` card next to
  `*EXPANSION,TYPE=ORTHO`; the free cube now matches alpha_i·L·dT on every axis to 1e-13 and the INCONCLUSIVE gate is
  gone (#170).
- **Exact B-rep STEP export:** `export-step --step` (occt build) rewrites a B-rep source through OCCT with its
  analytic surfaces and appends volume and centroid GVP, with no faceted label; `check-step` now also re-checks
  declared GVP. Without OCCT the mode is NOT CHECKED, exit 2 (#182).
- **Semantic GD&T rules** on the PMI read (R4, R6, R7, R8, R13, R14); all 18 NIST AP242 files pass (#178).
- **Thermal gap change:** a thermal case may declare a `gap` between two selectors; FAIL only with convergence
  evidence (#177).
- **quiddity spike** (`bench/quiddity-spike/`): 60/60 generated through holes found, no false positives; NIST could
  not be scored (no per-callout hole truth). Kept as a narrow candidate oracle for through holes only; no dependency
  added (#183).
- **Fixes:** an unproven STEP import never turns a GVP mismatch into FAIL (#174); the external benchmark passes
  `--deviation-mm` to `export-step --stl` (#181).

## 1.4.0 — 2026-12-07

Physics with evidence: FEA verdicts come with mesh-convergence proof and pass published benchmarks before they count.

- **Operating scenarios.** Declared scenarios; each one is covered by load cases or reported UNVERIFIED, with the worst
  case per scenario (#132).
- **Mesh convergence.** Richardson extrapolation and GCI over refined meshes; a result without convergence evidence is
  INCONCLUSIVE (#134). An oscillatory sequence passes only when the finest value plus half the band stays inside the
  tolerance (Stern et al. 2001) (#146).
- **FEA benchmarks gate CI**: analytic cantilever, modal frequencies, thick cylinder, plate with a hole and NAFEMS LE1
  (#135, #136, #137, #141); 3D stress-component probe (#136, #141).
- **CalculiX adapter** behind `solver: "calculix"` with cross-checks against the built-in solver (#146).
- **Modal check** couples to scenario excitation frequencies (#138).
- **Materials database** with sources, evidence class and a positive-definite stiffness check (#140).
- **Monte Carlo stack-up** with declared deviation distributions, scrap rate and sensitivity (#142).
- **Early v1.5 parts:** STEP import levels L3/L4 (assemblies, part ids and transforms in `import-step --json`, #147);
  AP242 semantic PMI reader with the CAx-IF Table 12 datum-count check (#148); uniform thermal expansion through
  CalculiX with analytic free- and fixed-bar benchmarks (#156); thermal CTE/Tg from the material profile and an
  isotropic free-cube benchmark matching alpha*L*dT to 1e-13 (#164; orthotropic expansion stays INCONCLUSIVE);
  STEP L1/L2 analytic-surface fixtures generated with Gmsh OCC (#161); geometric validation properties (volume,
  area, centroid) compared with the imported solid (#163).
- **Fixes:** the CalculiX deck wrote the first `*BOUNDARY` DOF on the keyword line, so one support was dropped since
  #146 (#164); the assembly-sequence time limit comes from `budget.json` (`assembly_sequence_seconds`, default 60),
  which removed an intermittent Full CI INCONCLUSIVE on slower runners (#165).
- **Release and CI fixes:** install.sh expects 1.4.0, missing-tool FEA tests skip without OpenSCAD (#151), LE1 on
  macOS accepts a closing-in INCONCLUSIVE inside tolerance (#153), MCP test tolerates a closed stdin (#154).
- **Security:** serde_json 1.0.154 → 1.0.157 for RUSTSEC-2026-0649 (scad-rust does not use `RawValue`).

## 1.3.0 — 2026-12-06

Mechanisms and undeclared defects: motion is checked between samples, and the validator finds what was not declared.

- **Continuous collision detection.** A benchmark first measured where sampled `motion-sweep` misses collisions
  (CCD-0, #94); conservative advancement then covers linear motion and rotation about a fixed axis (CCD-1/2, #102),
  coupled driven pairs (CCD-3, #114) and composed drivers per part (CCD-4, #118). An interval whose distance bound
  cannot stay above the required gap is split or INCONCLUSIVE, never PASS.
- **Kinematic graph.** Joints with degrees of freedom, Grübler mobility per grounded assembly (#101).
- **Assembly.** Blocking matrix along ±x/±y/±z and declared directions from collision sweeps (#96); straight-line
  insertion path per part (#113); hex-key/screwdriver envelope reaches each declared fastener, sized by the ISO 4762
  key for the thread (#104, #105).
- **Feature discovery and audit.** `discover-features` finds undeclared cylindrical holes and shafts (#107), bearing
  seats, counterbores and rectangular pockets (#112); a stepped bore whose walls together span the part counts as
  through, so real bearing seats over a shoulder are found (#123); a round bore floor is no longer a pocket (#125,
  checked on rendered STL). `scad-check audit` compares candidates with declarations and lists missing checks as
  unverified (#111). Threads and gears are not discovered yet.
- **Voxel whole-part audit** for narrow gaps and enclosed cavities, with the voxel pitch as uncertainty (#119).
- **Robust containment.** On-surface classification with exact `robust::orient3d`/`orient2d` on candidate triangles: a point on the surface is OnBoundary instead of whichever side the f64 winding sum gave (#103).
- **Joint contact records.** validate writes MEASURED joint-contact records with intervals (#108).
- **Render cache** resolves libraries the way OpenSCAD does; a part is uncacheable only when dynamic input is
  reachable from it (#110), so BOSL2 projects can use the cache.
- **`scad-check repair`.** From a failing fit it proposes a parameter change, re-renders, reruns the dependent checks
  and accepts only if the FAIL is gone and nothing got worse; protected parameters and locked limits are never touched
  (#121). A wrong declared gain is corrected by a secant through two renders. Gate measured on three validate-clean
  projects (#124): 6/6 seeded fit FAILs fixed in ≤ 2 tries, 0 regressions, 9/9 negative cases refused, self-test
  catches every proposal when validation is bypassed.
- **Component library.** Bearings from a sourced table; bearing seats name matching bearings (#123). Fastener tables
  (ISO 4762 key and head, DIN 934 and ISO 4032 nuts) come from Bossard data with source and status; a nut size missing
  from the chosen table uses the other table, then 1.8·d, each with a warning (#126).
- **For coding agents.** `AGENTS.md` and `examples/minimal_fit/`, a project `validate --all` accepts; a test shows
  each rule is load-bearing (#127).
- **Full CI fixes before the tag.** A declared contact that stays in touch (a lid turning on a plate, a slider on its
  rail) cannot be certified by conservative advancement, whose distance bound never leaves zero; such a pair now falls
  back to the sampled check and says so, instead of making the motion INCONCLUSIVE. The press-fit control of the
  seeded-defect benchmark declares its removal direction, which `assembly_sequence` needs since #96/#113.
- **Also contains (early v1.4): FMEA register** (#129). Optional `fmea.json`; `scad-check audit` links each failure
  mode to the checks that cover it, from a fresh signed `validate --all` receipt only; a mode is PASS only when every
  named check ran and passed, FAIL when any failed, otherwise UNVERIFIED. Structure only, not a safety certification.
- **Moved to v1.4:** skipping unchanged checks (incremental step 2), P65 Feature and Material types, motors in the
  component library.

## 1.2.0 — 2026-12-06

Stable output for agents and CI, and an isolated validator.

- **Result schema 1.0.** Every command writes one JSON envelope with `--result-json` (records from the Validation
  Record v2); a minor version only adds optional fields; 0.1 receipts stay readable. `CHECK_RESULT` lines unchanged.
- **Stable CLI.** `schema/cli-surface.json` freezes command names, long flags (and whether they take a value) and exit
  maps; a test rejects breaking changes and unrecorded additions (semver policy in `references/validation.md`).
- **MCP interface.** `scad-check mcp` over stdio: validate, measure, check_rules, emit_part, coverage; inputs come
  back only as untrusted data; no tool approves, signs or changes limits.
- **Parametric diagnostics.** A failing fit names its parameter, dependent parts and the clearance gain measured
  from two re-renders of that parameter, made the same way.
- **Incremental plan.** validate records per-check input hashes; `validate --since <result.json> --plan` lists which
  checks a change reruns, proven against full runs on gear_reduction. Skipping unchanged checks is planned for v1.3.
- **Sandboxed validator.** `scripts/validator/`: image with scad-check, pinned OpenSCAD, BOSL2 and Gmsh; no network,
  no compilers, non-root, read-only project, CPU/RAM/pids limits; the receipt key is mounted read-only and never
  reaches the project; trust chain in `docs/sandboxed-validator.md`.
- **Complexity budget.** Before rendering, validate checks parts, JSON nesting, motion samples, CSG nesting depth and
  boolean operations (from OpenSCAD's own CSG export), and rendered triangles after rendering; over a limit is
  INCONCLUSIVE (exit 2) naming limit and measured count; `budget.json` can raise limits, invalid values are a usage error.
- **R12 decision.** The pure-Rust boolean backend stays behind the `manifold-rust` feature: Manifold C++ remains a
  required dependency, build times were equal (29 s), so switching would not simplify install or CI.
- **Motion sweep: swallowed declared contacts** (merged before the tag, PR #93). A declared contact whose overlap at
  any motion sample exceeds 25 % of the smaller part's volume fails, as `collisions` already did for the static pose.

## 1.1.0 — 2026-12-06

One verification core: every check reads the same model of parts and joints, and results carry evidence.

- **Engineering model (P65).** One in-memory model (Part, Instance, Body, Joint, Scenario) with stable IDs
  and one name rule; validate builds it once and behavior, dynamics and drawing resolve through it. Name
  resolution is proven on a case-sensitive file system (D12). Feature and Material types moved to v1.2.
- **Validation Record v2 (P66).** fits, strength, metal strength, dynamics, dimensions, features, stackup,
  printability, motion sweep, FEA, collisions, fasteners and behavior write one record per judged result:
  checker version, geometry SHA-256, measured value with its interval, limit and its source, verdict and
  evidence class. A PASS whose geometry hash is missing becomes INCONCLUSIVE; a FAIL stays FAIL.
  Declaration-only checks (e.g. joints) keep validate's synthesized UNKNOWN/HEURISTIC record.
- **Measurement uncertainty (P64).** Intervals marked proven bound or empirical; an interval straddling the
  limit is INCONCLUSIVE (exit 5) and names what would resolve it. Mesh-vs-mesh collision results are exact
  for the STL (zero-width proven interval).
- **Formula registry.** 48 entries in `scad-modeler/formulas/`, each with source, status, units, validity,
  and a reference and negative test that run the checker's own code; `docs/formula-usage.md` maps every
  verdict-changing calculation to its ID.
- **Project tests.** `scad_tests.json` gains coaxial, motion-range and parameter-effect-direction
  requirements; coverage matrix, approval status and the fail-closed release gate.
- **Units in types.** `Length`, `Angle`, `Force`, `Stress` and frame-tagged points at the strength and
  motion-sweep boundaries.
- **Reference projects.** Plate, enclosure with lid and gear_reduction with broken variants run in ci-full.
- Fixes: printability no longer passes an untraceable result; check_features temp-file race (ci-full flake);
  behavior records hash the STL actually measured.

## 1.0.0 — 2026-12-04

- First stable release; same code as rc.2 apart from tests.
- Mutation testing (sampled) on the six critical verdict checks: 79 surviving mutants now killed by new
  tests; the tolerance gate of `dimensions` and the overlap depth of `collisions` are pinned end-to-end.
  About 64 sampled survivors remain open (tracked in `NEXT.md`, R2 residual).

## 1.0.0-rc.2 — 2026-12-04

- macOS archive: liblzma is now linked statically. The rc.1 macOS binary needed Homebrew `xz`
  (`/opt/homebrew/opt/xz/lib/liblzma.5.dylib`) and did not start on a Mac without it.
- The release workflow refuses a binary that links any library outside the operating system.
- Fixed a race in `behavior`: parallel render workers could share one scratch directory (macOS clock
  ticks in microseconds) and one deleted it under the other, giving a spurious render FAIL.
- Otherwise identical to rc.1 (not published: its draft release was never made public).

## 1.0.0-rc.1 — 2026-12-04

First release candidate of the Rust-only skill set. It replaces the frozen Python skills
(`openscad-cad-skills` `01c0132`).

### What is in it
- One `scad-check` binary with 56 subcommands covering every Python checker: geometry, collisions,
  motion sweep, fasteners, fits, printability, strength, metal, FEA (Gmsh + Rust solver), dynamics,
  drawings, GenKit `emit-part`, STEP import/export, rule gate, receipts and the Claude Code stop hook.
- No Python anywhere: no `.py` files, no venv, no `python3` calls in scripts, tests or CI.
- Render and verdict cache keyed on the `include`/`use` closure, `-D` values, OpenSCAD version and
  environment; files using `rands`, `import`, `text` or `surface` are never cached.
- Parallel OpenSCAD renders with time limits (OpenSCAD 600 s, Gmsh 180 s).
- Optional `--features occt`: foreign STEP surfaces (B-spline, cone, sphere, torus) read through
  OpenCASCADE and triangulated to within 0.5 % of the B-rep volume.
- Platforms: macOS arm64 and Linux x64. Windows support was removed.

### Evidence
- 261 Rust tests; 122 shell fixtures plus the 59-case GenKit suite, all green with `python3` blocked
  and `SCAD_TEST_REQUIRE_TOOLS=1`.
- Against the Python reference suite (201 fixtures): 178 match. The other 23 test Python internals
  (15), the Python FEA/dynamics stub harness (2, replaced by Rust tests and a real-Gmsh fixture) or
  Python-specific cache/slicer/STEP/tessellation plumbing (6); none is a Rust PASS where Python FAILs.

### Known limits (why this is a release candidate)
- Open false-PASS classes inherited from the reference: P62 (body fully inside another),
  P78 (seat obstruction, rotated slab), P80 (cavity vented by a hole under 3.5 mm).
- Mutation testing (`cargo mutants`) and the planted-defect benchmark have not been rerun on Rust;
  the published 35/35 and 15/15 figures were measured on the Python reference.
- FEA is linear static only; motion checking samples positions and is not a proof.
- OpenCASCADE reads run in-process without their own time limit.
