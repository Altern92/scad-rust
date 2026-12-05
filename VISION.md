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

- **Continuous collision detection** — time of impact by conservative advancement between sweep samples (`parry3d` is
  already a dependency of `scad-mesh`; FCL as a reference). A collision that cannot be excluded between samples is
  INCONCLUSIVE.
- **Kinematic graph** — joints with degrees of freedom, closed loops, under/over-constrained assemblies.
- **Assembly path and tool access** — each part reaches its place without collision; screwdriver/hex key/wrench
  envelope reaches each fastener.
- **Swallowed declared contacts** — motion-sweep applies the 25 % swallowed-part rule to declared contacts, as
  `collisions` already does.
- **Feature discovery** — extend the existing feature/bore inference to find candidate holes, shafts, bearing seats,
  bolt holes, threads, gears, pockets and gaps that were not declared. Output is a list of candidates with measured
  values, never a verdict on its own.
- **`scad-check audit`** — compares discovered candidates with the declarations and the coverage matrix: "8 bolt holes
  found, 3 have no `fasteners.json` entry", "moving assembly without end positions", "motor mount without a load
  case". Reports missing checks as unverified.
- **SDF / voxel whole-part audit on the CPU** — thin walls, closed cavities, blocked channels, small gaps, unreachable
  faces, with the voxel pitch as uncertainty. Gate: P64 uncertainty and P65 model done.
- **Automatic repair** (`scad-repair`) — from a structured FAIL (controlling parameter, allowed range, dependants)
  propose a parameter change, rerun every check that depends on it, and accept it only if the FAIL is gone, no other
  check got worse, and no locked requirement, protected parameter or limit was touched. Gate: P83 hint fields and
  parametric diagnostics stable; measured on the reference projects: ≥ 80 % of FAILs fixed in ≤ 2 tries with zero new
  regressions.
- **Component library** — bearings, fasteners, motors with source and reliability tag (extends the fastener catalog).

## v1.4 — physics with evidence

- **Materials database** — values with cited source and uncertainty; orthotropic values for printed parts.
- **Scenarios and load cases** — the `Scenario` type from P65 used by checks: normal, max load, min/max temperature,
  emergency stop, jammed mechanism, transport, assembly, maintenance; combinations checked, worst case reported.
- **FEA verification** — analytic benchmarks (beam, plate with hole, pressure vessel) in CI; a FEA result needs a
  mesh-convergence series, otherwise exit 5. Verification, convergence and validation reported apart.
- **External solver adapters** — CalculiX first, behind the result schema; missing solver = exit 2.
- **Modal analysis extension** — the existing modal check (`fea/modal.rs`, `check-dynamics`) gets analytic benchmarks
  and scenario coupling (motor speed vs natural frequency).
- **Monte Carlo tolerances** on `check_stackup` — expected scrap rate and most sensitive dimensions, with correlated
  dimensions and per-process distributions. Gate: `check_stackup` unit tests and a real deviation data source;
  worst-case and RSS stay the default.
- **FMEA register** — each failure mode (shaft fracture, gear jam, bearing overload, bolt loosening, resonance,
  overheating, fatigue) linked to a feature, its effect and the check that covers it; failure modes with no check show
  as unverified. Structure only, not a safety certification.
- **Tribology** (`scad-tribology`) — friction, bearing L10 life, gear contact stress, wear, preload loss — only with
  cited data per material pair.

## v1.5 — standards and exchange

- **STEP AP242 with PMI** — read tolerances and annotations. Export: a smooth B-rep only when the source is a B-rep
  (OCCT); geometry from OpenSCAD meshes is exported faceted with its declared deviation, never presented as exact.
- **GD&T checks** on the PMI read above; **NIST test models** as a benchmark.
- **Thermal** adapters (expansion, gap change in use) — through an external solver, with benchmarks.

## v1.6 — manufacturing

- **Manufacturing profiles** — fdm/sla/sls/CNC rule sets as versioned data.
- **Slicer and G-code gate** — slice with a pinned slicer, check supports, bridges, first layer against the profile.
- **Print orientation search** (Printability 2.0) — many orientations scored on supports, bridges, weak layers,
  material.
- **3D diagnostic viewer** — reads the Validation Record and colours failing places; computes nothing itself.

## v1.7 – v1.9 — directions

- Durability and maintenance analysis (fatigue, service access, wear over life).
- Independent comparison of CAD/CAE results (our numbers vs an external solver or a measured part).
- Search over design variants: only variants that pass the release gate are kept.

## v2.0 and later

- Integrated design-and-verify loop: requirements → generated variants → full verification → approved design.
- GPU compute backend (`scad-compute` with `-cpu` reference, `-wgpu`, `-cuda`), distributed validation — only by the
  GPU rule above and after measuring that a single machine is the bottleneck.
- Metrology import (measured part vs model).
- Published crates (`scad-decl`, `mesh-invariants`, `scad-gates`; contribute to `mesh-repair` upstream) once the API is
  stable and a registry check shows the niche is still empty.
- Viewer as a product (licence, platforms, price) once it has real users and code ownership is clear.
- CFD, topology optimisation, parameter optimiser — separate products, only for a concrete project with analytic
  benchmarks.
- **P57** drawing parity rest; **P31** creep/relaxation once a cited data source exists.

Sources: replanning discussion 2026-12-05; Obsidian vault notes "scad-rust GPU CAE vizija", "Rust crate'ai 3D
validacijai", "scad-rust plano auditas 2026-12-03".
