# VISION — where scad-rust may go after v1.2 (as of 2026-12-05)

`NEXT.md` holds the concrete, measurable work for the next versions (v1.0.x – v1.2). This file holds the longer
direction. Nothing here is a commitment: an item moves into `NEXT.md` only when the version before it is closed and
its entry gate is measured. The ground rules and "Not in scope" list in `NEXT.md` apply here too.

**Core idea.** A CAD tool checks what the designer declared. scad-rust should also look for what the designer (human or
AI) did not declare: undeclared defects, missing requirements, unchecked features — and report them as unverified or
INCONCLUSIVE, never as PASS.

## Rules for every item below

- **Not checked is never PASS**, and a discovered candidate (a feature, a defect, a missing check) is a candidate until
  a human or a declaration confirms its purpose.
- **Discretised methods** (SDF, voxels, sampling, Monte Carlo) report their resolution as an uncertainty; near a limit
  they give INCONCLUSIVE, not PASS.
- **Data needs a source.** Material, friction, wear, deviation and fatigue values come from a cited source with an
  uncertainty (the P31 rule); no source, no verdict.
- **GPU** is a conservative pre-filter only: it may skip work only with a proven bound (it may never drop a possible
  collision), and the final verdict is computed on the CPU in f64. GPU work starts only when a profile of a real model
  shows a CPU check that is slow, parallel enough to benefit, fits in memory, and a prototype measures a real speedup
  including transfer cost.
- Every new checker comes with reference cases, broken variants and a mutant run, as in `NEXT.md` §0.

## v1.3 — mechanisms and undeclared defects

- **Continuous collision detection** — first measure where the current `motion-sweep` misses collisions, then add
  conservative advancement in stages: CCD-1 linear motion of one body, CCD-2 rotation about a fixed axis, CCD-3
  coupled bodies, CCD-4 general paths. The base bound: if two bodies are `d0` apart and no surface point moves faster
  than `Vmax`, then `d(t) ≥ d0 − Vmax·Δt`; an interval whose bound stays above the required gap is safe, otherwise it
  is split or reported INCONCLUSIVE. `parry3d` (already a dependency of `scad-mesh`) has nonlinear shape casting; the
  Tight Inclusion benchmark (Wang et al. 2021, 60 million vertex-face and edge-edge queries with ground truth) tests
  the triangle-level predicates, but it does not by itself prove rigid-mechanism sweeps.
- **Kinematic graph** — joints with degrees of freedom, closed loops, under/over-constrained assemblies.
- **Assembly path and tool access** — each part reaches its place without collision; screwdriver/hex key/wrench
  envelope reaches each fastener.
- **Swallowed declared contacts** — motion-sweep applies the 25 % swallowed-part rule to declared contacts, as
  `collisions` already does.
- **Feature discovery** — extend the existing feature/bore inference to find candidate holes, shafts, bearing seats,
  bolt holes, threads, gears, pockets and gaps that were not declared. Output is a list of candidates with measured
  values and a confidence, never a verdict on its own. Data model: an attributed adjacency graph (faces with surface
  type, area, normal; face pairs with angle and concave/convex), searched with deterministic rules; the AAGNet line
  of work uses the same graph with a neural network, which is not needed here. On meshes, faces are first grouped into
  planar/cylindrical patches; on STEP the B-rep faces are used directly.
- **`scad-check audit`** — compares discovered candidates with the declarations and the coverage matrix: "8 bolt holes
  found, 3 have no `fasteners.json` entry", "moving assembly without end positions", "motor mount without a load
  case". Reports missing checks as unverified.
- **SDF / voxel whole-part audit on the CPU** — thin walls, closed cavities, blocked channels, small gaps, unreachable
  faces, with the voxel pitch as uncertainty. Gate: P64 uncertainty and P65 model done. Inside/outside by fast
  generalized winding numbers (Jacobson et al. 2013; Barill et al. 2018), which work on meshes with holes and
  self-intersections — but a robust inside/outside answer never makes an open or non-manifold mesh pass the topology
  check. Per-facet wall thickness and gap by ray casting, as in the metal-AM suitability work of Maier et al. 2026
  (they chose rays over inscribed spheres for speed; spheres stay the reference for tests).
- **Robust geometry where it decides a verdict** — adaptive-precision predicates (Shewchuk; the `robust` crate,
  MIT/Apache-2.0) for orientation and inside tests near degenerate configurations: fast `f64` first, exact only when
  the fast answer is uncertain. Exact mesh booleans (Cherchi et al. 2020, 2022; Lévy 2025) serve as references in the
  `mesh_boolean` tests and the R12 Manifold spike. Exact predicates alone do not make a whole boolean or distance
  computation exact.
- **Assembly blocking matrix** — which part blocks which along ±x/±y/±z (and declared directions) from collision
  sweeps; extends `check-assembly-sequence` before any general path planner.
- **Automatic repair** (`scad-repair`) — from a structured FAIL (controlling parameter, allowed range, dependants)
  propose a parameter change, rerun every check that depends on it, and accept it only if the FAIL is gone, no other
  check got worse, and no locked requirement, protected parameter or limit was touched. Gate: P83 hint fields and
  parametric diagnostics stable; measured on the reference projects: ≥ 80 % of FAILs fixed in ≤ 2 tries with zero new
  regressions. Unlike a vision-model feedback loop (CADCodeVerify, Alrashedy et al. 2025), the feedback here is the
  deterministic checks, not images.
- **Component library** — bearings, fasteners, motors with source and reliability tag (extends the fastener catalog).
  Bearings and fasteners done in v1.3.0; motors moved to v1.4.

## v1.4 — physics with evidence

- **Materials database** — values with cited source and uncertainty; orthotropic values for printed parts (E₁₋₃,
  G₁₂/G₁₃/G₂₃, ν₁₂/ν₁₃/ν₂₃, orientation, strength per direction, the manufacturing profile they were measured for), with
  a check that the stiffness matrix is positive definite. FEA levels: FEA-1 nominal homogeneous material, FEA-2
  calibrated to a measured manufacturing profile, FEA-3 slicer/G-code based; none replaces physical tests.
- **Scenarios and load cases** — the `Scenario` type from P65 used by checks: normal, max load, min/max temperature,
  emergency stop, jammed mechanism, transport, assembly, maintenance; combinations checked, worst case reported.
- **FEA verification** — analytic benchmarks (beam, plate with hole, pressure vessel) in CI; a FEA result needs a
  mesh-convergence series, otherwise exit 5. Verification, convergence and validation reported apart.
- **External solver adapters** — CalculiX first, behind the result schema; missing solver = exit 2.
- **Modal analysis extension** — the existing modal check (`fea/modal.rs`, `check-dynamics`) gets analytic benchmarks
  and scenario coupling (motor speed vs natural frequency).
- **Monte Carlo tolerances** on `check_stackup` — expected scrap rate and most sensitive dimensions, with correlated
  dimensions and per-process distributions. Gate: `check_stackup` unit tests and a real deviation data source;
  worst-case and RSS stay the default. Next step for 3D assemblies: the unified Jacobian–Torsor model (small
  displacements and rotations, 6 components per feature) for spatial and angular deviations of shafts, bearings and
  gear trains.
- **FMEA register** — each failure mode (shaft fracture, gear jam, bearing overload, bolt loosening, resonance,
  overheating, fatigue) linked to a feature, its effect and the check that covers it; failure modes with no check show
  as unverified. Structure only, not a safety certification.
- **Tribology** (`scad-tribology`) — friction, bearing L10 life, gear contact stress, wear, preload loss — only with
  cited data per material pair.

## v1.5 — standards and exchange

- **STEP in levels**, each with its own tests: simple solids → curved surfaces → multi-part assemblies → part IDs and
  transforms → materials and properties → PMI read → semantic GD&T checks → B-rep export. Export: a smooth B-rep only
  when the source is a B-rep (OCCT); geometry from OpenSCAD meshes is exported faceted with its declared deviation,
  never presented as exact.
- **Spike before writing our own feature recognizer:** `quiddity` (Rust, Apache-2.0, B-rep feature recognition and
  revision matching from STEP; 0.7.1-rc.1 on crates.io, 2026-12-04). Timebox 2–3 days: 20–50 of our STEP models plus
  NIST models, false positive/negative table, values and speed. Use it as an independent oracle or drop it.
- **GD&T checks** on the PMI read above; **NIST test models** as a benchmark.
- **Thermal** adapters (expansion, gap change in use) — through an external solver, with benchmarks.

## v1.6 — manufacturing

- **Manufacturing profiles** — fdm/sla/sls/CNC rule sets as versioned data.
- **Slicer and G-code gate** — slice with a pinned slicer, check supports, bridges, first layer against the profile.
- **Print orientation search** (Printability 2.0) — many orientations scored on supports, bridges, weak layers,
  material.
- **3D diagnostic viewer** — reads the Validation Record and colours failing places; computes nothing itself.

## v1.7 — durability and independent comparison (scope set 2026-12-09)

- **Fatigue life over a duty cycle** — a `fatigue_life` case in `metal_loads.json`: load blocks (amplitude, mean,
  cycles) → Goodman-equivalent amplitude → Basquin S-N life (FAT-010) → Palmgren–Miner damage (FAT-011) against a
  required life. Today `metal_strength` answers only "infinite life or not" at one stress state.
- **Independent comparison** — a `compare` subcommand: our MEASURED records vs values from an external solver
  (CalculiX `.dat`) or a measured part (CSV), per record id with a stated tolerance; the result is a record of its
  own, never a silent overwrite.
- **Design variant search** — a `variants` subcommand: run `validate` over a declared parameter grid (`-D`
  overrides), keep only variants that pass the release gate, report why the others failed.
- **Service access** — maintenance items declared in the plan (filter, battery, fastener) must have a tool path
  that the assembly-insertion check can sweep; extends `check-service-envelope`.

## v1.8 – v2.0 — planned (scope set 2026-12-09)

The release-by-release plan with acceptance criteria and the v2.0 release criteria is `docs/roadmap-v2.md`
(evidence: `docs/research/2026-12-v18-v20-research.md`). In short:

- **v1.8 — speed, trust, wear, scan groundwork:** per-check timings; verdict cache for the expensive mesh checks
  (warm validate is as slow as cold today, 12.5 s on `gear_reduction`); H4 false-PASS mutants finished; a narrow wear
  check (PV against a cited limit, Archard depth only inside the tested PV window; FDM materials INCONCLUSIVE);
  point-cloud ingest; least-squares fits checked against the NIST reference sets.
- **v1.9 — registration, deviation, requirements:** point-to-plane ICP with degeneracy diagnostics; signed deviation
  maps; an ISO 14253-1 style decision rule (frozen only after reading the standard); a requirements file with
  coverage; a seeded sampler for `variants`; the P65 Feature type.
- **v2.0 — the loop closes:** cheap-before-expensive cascade, `approve` with an auditable `approved.json` and
  `--verify`, a loop benchmark in CI, minimum-zone flatness, the NIST AMMT X4 scan end to end.

## Later, under conditions

- GPU compute backend (`scad-compute` with `-cpu` reference, `-wgpu`, `-cuda`), distributed validation — only by the
  GPU rule above and after measuring that a single machine is the bottleneck.
- Published crates (`scad-decl`, `mesh-invariants`, `scad-gates`; contribute to `mesh-repair` upstream) once the API is
  stable and a registry check shows the niche is still empty.
- Viewer as a product (licence, platforms, price) once it has real users and code ownership is clear.
- CFD, topology optimisation, parameter optimiser — separate products, only for a concrete project with analytic
  benchmarks.
- **P57** drawing parity rest; **P31** creep/relaxation once a cited data source exists.
- After v2.0: the living catalogue of directions, the GPU computing and simulation plan with its entry gates, and
  proposed corrections to the v1.9–v2.0 plan are in [`docs/vision-post-v2.md`](docs/vision-post-v2.md) (2026-12-12).
- After v2.0, ideas from the 2026-12-10 review (none started):
  - stale-evidence detection: link the verdict-cache sha256 keys to `approved.json` and flag an approval whose inputs
    have changed;
  - worst-case search over the declared tolerance interval instead of the nominal value only;
  - QIF (ISO 23952) export of measured characteristics;
  - per-printer and per-material calibration profiles for the printability limits.

Sources: replanning discussion 2026-12-05; Obsidian vault notes "scad-rust GPU CAE vizija", "Rust crate'ai 3D
validacijai", "scad-rust plano auditas 2026-12-03", "Repozitorijos funkcionalumo apžvalga".

## Literature (title and abstract checked against the PDF, 2026-12-05)

Full review with themes, verification marks and a reference list: [`docs/literature-review.md`](docs/literature-review.md).

- Singh, Dubey, Amador Herrera — *CADEngBench: It Looks Like CAD, but Does It Work?* arXiv 2608.09296 (2026).
  300 parametric parts / 600 tasks with B-rep validity, DFM, parameter perturbation, functional edits and CalculiX FEA;
  150 assembly pairs with joint grounding and kinematics.
- Mallis et al. — *Text-to-CAD Evaluation with CADTests*. arXiv 2605.07807 (2026). Executable tests per prompt
  (CadQuery-based), mutation score to judge test suites.
- Zhang et al. — *BenchCAD: A Comprehensive, Industry-Standard Benchmark for Programmatic CAD*. arXiv 2605.10865
  (2026). 17,900 execution-verified CadQuery programs, 106 part families, CC-BY-4.0.
- Lee, Kim, Lim, Mun — *Design rule formalization from documented requirements for detailed 3D CAD model
  verification*. Scientific Reports (2026, in press), doi 10.1038/s41598-026-64993-9. RASE-based rule layers.
- Alrashedy et al. — *Generating CAD Code with Vision-Language Models for 3D Designs* (CADCodeVerify, CADPrompt 200
  prompts). ICLR 2025, arXiv 2410.05340. GPT-4: 7.30 % lower point-cloud distance, 5.5 % higher compile rate.
- Maier, Appelt, Ellsel, Göhlich — *Automated suitability assessment of metal parts for additive manufacturing*.
  Int. J. Adv. Manuf. Technol. (2026), doi 10.1007/s00170-026-19392-9. Orientation-sphere scoring; ray-based wall
  thickness and gap per facet.
- Wang, Ferguson, Schneider, Jiang, Attene, Panozzo — *A Large-scale Benchmark and an Inclusion-based Algorithm for
  Continuous Collision Detection*. ACM TOG (2021), doi 10.1145/3460775.
- Jacobson, Kavan, Sorkine-Hornung — *Robust Inside-Outside Segmentation using Generalized Winding Numbers*.
  SIGGRAPH 2013.
- Barill, Dickson, Schmidt, Levin, Jacobson — *Fast Winding Numbers for Soups and Clouds*. ACM TOG (2018),
  doi 10.1145/3197517.3201337.
- Cherchi, Livesu, Scateni, Attene — *Fast and Robust Mesh Arrangements using Floating-point Arithmetic*. ACM TOG
  (2020), doi 10.1145/3414685.3417818.
- Cherchi, Pellacini, Attene, Livesu — *Interactive and Robust Mesh Booleans*. arXiv 2205.14151 (2022).
- Lévy — *Exact Predicates, Exact Constructions, and Combinatorics for Mesh CSG*. ACM TOG (2025),
  doi 10.1145/3744642.
- Not checked against a PDF (cited from the review only): Shewchuk 1997 adaptive predicates; Jacobian–Torsor
  tolerance papers (2003–2021); AAGNet and other feature-recognition papers; NASA-STD-7009B; metamorphic-testing
  papers; assembly/disassembly planning reviews.
