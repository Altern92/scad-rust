# Vision after v2.0 (living document, started 2026-12-12)

This file collects where scad-rust may go **after v2.0**, so it can be improved over time. It is not a plan:
nothing here is a commitment, and an item moves into `docs/roadmap-v2.md` (or its successor) only when its entry
gate below is measured and the owner accepts it. `VISION.md` (direction up to v2.0) and the ground rules in
`NEXT.md` §0 still apply, and they win whenever this file disagrees with them.

**How to edit this file.** Add a dated line to the change log at the end. Mark every factual claim as
✓ (checked against a primary source, with the source named) or ◇ (taken from a tool or report and not checked).
Do not delete a rejected idea. Move it to "Rejected or deferred" with the reason.

## 1. Positioning

scad-check is an **independent, fail-closed engineering verification engine**. It is not a CAD generator, an agent
platform or a general CAE suite. The credible v3.0 claim is:

> These declared requirements were verified for these identified variants and operating conditions, using these
> applicable sources and numerical or measurement assumptions. The approval can be re-executed, and changed or
> missing evidence cannot silently keep it alive.

The likely bottleneck after v2.0 is defensible applicability and use by people other than the author, not the
number of checkers. ◇ (This is a strategic inference; there is no market data yet.)

## 2. Inputs

Three deep-research reports from 2026-12-12 answered one self-contained prompt (project state, rules, roadmap up to
v2.0, post-v2.0 candidates). Their quality varied:

| Report | Value | Notes |
|---|---|---|
| A "Strategic roadmap v2.1–v3.0" | low | Misread the project: proposed Rust `#[check(...)]` attributes on OpenSCAD modules. About half its "new" items already exist (NAFEMS LE1 in CI, CalculiX adapter, approval manifest, guard band, variant perturbation). |
| B "offline synthesis" | medium | Sensible directions with almost no sources. "wgpu 10–50×" is unsupported. Proposes Windows, which conflicts with the platform rule. |
| C sourced report (171 references) | high | Grades its evidence A/B/C, separates its proposals from facts, and found real gaps in the current plan (§3). Most of this file follows C. |

All three agree on these points:
- Evidence freshness comes first.
- Next is worst-case verification over tolerance intervals.
- QIF export, calibration profiles and an adversarial or hidden benchmark should follow.
- A second modelling front end (CadQuery/build123d) is worth adding, but only later.
- GPU work comes last and only after measurement.
- No GUI, no SysML/SACM and no agent platform.

## 3. Corrections proposed for the current plan (v1.9–v2.0)

These came from report C. They concern work that is already planned, so they are listed first. Each one is a
proposal: the owner decides whether it becomes an AC in `docs/roadmap-v2.md` / `docs/VIZIJA-AC.md`.

1. **Pitch is not an uncertainty bound.** Rule 2 says that discretised methods report their resolution as
   uncertainty, but a voxel pitch or sample spacing does not by itself bound a derived thickness, distance or
   missable feature size. For each discretised checker, document the actual relationship between cell
   classification, surface-location error, distance error and the smallest feature that can be missed. Either
   prove an enclosure or state a narrower claim.
2. **Approval time-of-check / time-of-use.** `approval approve` (v2.0 item 15) must detect when the model or any
   input changes between the checking run and the moment `approved.json` is written.
3. **R7 needs absolute times.** "Warm ≤ 40 % of cold" can be met through an unusually expensive cold run or a nearly
   empty warm path. Report absolute seconds as well, and test correctness after each dependency change, not speed
   alone.
4. **Feature ID evolution policy** (v1.9 item 13). Define what happens when a feature is preserved, split, merged,
   deleted or ambiguous. An ID that silently moves to the wrong face is worse than a failed lookup: the dependent
   requirement must become UNVERIFIED.
5. **Kinds of uncertainty in the schema.** Keep apart deterministic numerical enclosures, statistical confidence
   intervals, measurement coverage intervals (with coverage factor), unquantified model-form uncertainty, and
   applicability limits. A 95 % coverage interval is not a guarantee, and "never PASS on INCONCLUSIVE" must not be
   advertised as "zero probability of accepting a bad part".
6. **"Data needs a source" means an applicable source.** A cited value can be inapplicable because of temperature,
   orientation, process, surface or loading history. Example: the igus PV limit is stated at +20 °C, while
   `check-wear` (after #242) gives PASS with a caveat anywhere in −40…130 °C. Decide whether that should stay
   PASS-with-caveat or become INCONCLUSIVE outside a temperature window the source supports. Definitional constants
   and analytic identities do not need experimental uncertainty.

Also from C: R4 (five designs, all seeded violations rejected) is a regression result, not a reliability estimate.
R6 must name its mutation operators and tested domain. Passing the 18 NIST AP242 files is fixture coverage, not
complete AP242/GD&T support. A hash proves identity and a signature proves who signed; neither proves technical
truth.

## 4. Direction catalogue

Effort: S ≈ one focused week, M ≈ two weeks, L ≈ several gated increments, all including tests and docs. Every new
checker still needs reference cases, broken variants and a mutation run (`NEXT.md` §0).

### D1. Evidence freshness and portable approval packages (M)
Build a versioned dependency manifest: approval → requirement → check → evidence → exact source, tool, material,
model and library inputs (contents, not file names). Separate "valid historical approval" from "valid against
current inputs". Builds on v2.0 `approved.json` and the v1.8 verdict-cache keys; this is the post-v2.0 "stale
evidence" idea.
- Given an approved design, when a material value, load, requirement, included library or solver binary changes,
  then current-applicability verification blocks reuse and names the affected descendants.
- Given altered geometry, evidence or manifest, when verification runs, then it cannot approve, and the historical
  record is not rewritten.
- Given an unchanged package verified offline, then the scoped verdict reproduces, and any unavailable dependency
  is UNVERIFIED.

Risk: over-invalidation (a comment change invalidates an expensive FEA). Hash normalised inputs where this can be
proven safe.

### D2. A small trusted approval core (M)
Isolate status aggregation, requirement–check joins, applicability and approval eligibility into one small module.
Model-check it (Kani ◇) or test it exhaustively before any numerical formalisation.
- Given every bounded combination of requirement states, then any required FAIL, UNVERIFIED, INCONCLUSIVE, missing
  result or tool failure prevents approval.
- Given NaN, infinity, malformed units, duplicate IDs, truncated output, timeouts or contradictory records, then
  none becomes PASS.

"Rust is memory-safe" is not "verdicts are sound", and "formally verified checker" must not be used as a product
claim (Kani over-approximates some float operations ◇).

### D3. Adversarial approval benchmark and checker red team (M, recurring)
Extend the five R4 reference designs into a public challenge pack plus a small, independently reviewed holdout. The
holdout should use different dimensions, construction and failure mechanisms; commit its hashes before evaluation
and publish retired sets. Report a vector, not a score: false approvals, false rejections, UNVERIFIED/INCONCLUSIVE
rates, coverage per variant, runtime, manual effort and results per failure family. Include agent-gaming cases:
editing requirements to fit the model, suppressing a check, reusing an old receipt.

Track mutation populations separately: checker code, geometry, requirement/evidence, workflow (timeout, partial
output, changed after check) and adversarial agent behaviour. Add metamorphic tests where exact references are
expensive:
- A rigid transform of a whole assembly keeps internal clearances.
- Reordering parts or triangles changes nothing.
- A consistent unit change keeps the physics.
- More declared uncertainty never turns INCONCLUSIVE into PASS.

These relations have limits: rotating a part on the build plate changes printability, and scaling does not
preserve stress. Related prior art ◇: CADTests mutation sets, CADEngBench layered failures, CADGenBench private
references.

### D4. Lightweight assurance and applicability records (S–M)
A one-page record per physics-backed requirement: claim and intended use, acceptance threshold, checked
variant/load/environment envelope, evidence with its independent origin, numerical and measurement uncertainty,
known limits, unresolved items, reviewer decision and artifact identity. It takes NASA-STD-7009B's
intended-use/pedigree/validation-domain idea ◇ without SysML/SACM. A result outside a benchmark's declared domain
(e.g. beyond small-strain linear elasticity) cannot support an in-domain claim.

Keep three coverage notions apart; none implies the others:
- requirements covered by checks;
- discovered features covered by declarations;
- failure modes covered by suitable evidence.

### D5. Inspection plans and datum-controlled registration (M)
A reusable plan with characteristic IDs, datum regions, allowed registration degrees of freedom, excluded surfaces,
minimum observations and an uncertainty budget.
- Given a displaced hole and a plan tied to mounting datums, then the hole is judged in the datum frame and is not
  absorbed by a whole-part best fit.
- Given a scan missing the bore surface, then bore diameter is UNVERIFIED even if the global deviation map looks
  fine.

Cheap gauge/CSV measurements tied to a characteristic are a first-class input, not second best. NIST ATS validates
fitting algorithms only, not the scanner, alignment or surface selection ◇.

### D6. Uncertainty-complete form evaluation (M, then L)
Strengthen minimum-zone flatness before adding more GD&T symbols. Report the association method, observed surface
extent, optimiser gap, measurement uncertainty and representation/discretisation bounds separately. An optimiser
enclosure straddling the limit gives INCONCLUSIVE. A result on a finite point set describes that set unless a
surface-coverage bound is supplied.

### D7. QIF (ISO 23952) as an exchange adapter (M)
Export a declared, narrow profile: part identity, characteristic identity, nominal/tolerance, supported results,
units. Validate it against the pinned QIF schemas. Unsupported modifiers or datum constructs are named, never
approximated. INCONCLUSIVE never maps to a pass status. Start only when one real consumer exists. QIF stays an
exchange boundary, not the internal model.

### D8. Measured manufacturing calibration profiles (M)
Fit a simple compensation model with uncertainty from repeated hole/shaft coupon measurements, bound to machine,
material, orientation, slicer/process revision and diameter range.
- Holdout coupons report bias, residuals and interval coverage, compared with no compensation.
- A changed material, orientation or process refuses the old profile.
- Compensated geometry reruns every affected fit, strength and printability check.

Risks: pseudo-replication from one print, and drift. This is the existing "captive-pocket calibration on real
parts" item.

### D9. Bounded tolerance verification, analytic first (M, then L)
For a signed margin g(x) over the admissible tolerance box X, PASS only when a valid lower enclosure proves
inf g ≥ 0. FAIL needs a validated violating witness. INCONCLUSIVE when the budget runs out or the enclosure
overlaps the limit. Start with dimensional stacks, radial/axial clearances and thermal expansion. Use an interval
solver behind an adapter (IBEX, LGPL-3.0 ◇; its old domain now hosts unrelated content).
- Given a narrow interior violation that sampling misses, bounded subdivision finds a witness and rejects the
  design.
- An exhausted budget reports the unresolved boxes.

Risks: interval dependency blow-up; correlated tolerances treated as independent; bounds that no longer hold
across topology changes.

### D10. Search that keeps the approval boundary (S–M)
Optimisers, FORM/SORM and surrogates (Kriging/GP) may propose candidates, rank them and find worst-case witnesses.
Only the normal verifier and a proven bound engine issue verdicts. Three modes stay separate:
- bounded robustness, which can support PASS;
- statistical reliability, which needs sourced distributions;
- search, which never proves the rest of the domain.

GP variance is not an error bound. FORM and SORM estimates can differ by about an order of magnitude ◇ (OpenTURNS
example).

### D11. One neutral front-end adapter (M; gated on demand)
A CadQuery runner contract producing STEP, a parameter manifest, part transforms and characteristic references.
Checking and approval stay in Rust. build123d would follow through the same contract.
- A STEP file without a parameter-to-feature map can be measured, but `repair` does not invent an editable
  parameter.
- If topology-changing edits leave a selector without a unique match, dependent requirements become UNVERIFIED.

Shared OCCT underneath both paths is not independent corroboration. Gate: three independent external design
attempts or one sustained integration partner.

### D12. Physics depth through qualified recipes (M per recipe)
Order by available scope, references and data, not by impressiveness:

| Physics | Recommendation |
|---|---|
| Prescribed-temperature linear thermoelasticity | First candidate. It builds on the thermal gap and CalculiX. |
| Frictionless elastic contact, bolt preload | Second, only if a real assembly needs it. Check equilibrium, penetration and mesh sensitivity. Non-convergence gives INCONCLUSIVE. |
| Linear forced response / harmonic | Conditional. Needs defensible damping data. |
| Metal elastic-plastic | Only with a narrow sourced constitutive curve and a benchmark. |
| Printed-polymer anisotropy, orientation-aware fatigue knock-downs | Deepen data provenance first. NIST AMB2018-03 is process-specific evidence ◇, not "all FDM". Missing Z-direction data gives UNVERIFIED or INCONCLUSIVE. |
| Creep / relaxation | Deferred until a real sustained-load project and time–temperature data exist. |
| General tribology / wear | Keep the narrow cited-PV, tested-window policy. |
| In-situ AM monitoring | May be ingested later as observations; never an approval engine. |

Comparing two solvers is code verification. Comparing them with experiment is validation. If both use the same
wrong boundary conditions, their agreement settles nothing. A converged singular peak stress is not a result:
GCI is valid only where its assumptions hold.

## 5. GPU computing and simulation

GPU work stays under `VISION.md`'s rule: a GPU is a **conservative pre-filter only**, it may skip work only with a
proven bound (never drop a possible collision), and every final verdict is computed on the CPU in f64.

### 5.1 Where a GPU could help (potential, not measured ◇)
From the vault note "scad-rust GPU CAE vizija" (2026-12-03):

| Workload | Potential | What it would serve |
|---|---|---|
| Ray–triangle, point-in-mesh, BVH queries | very high / high | holes, wall thickness, cavities, inside/outside |
| Mesh-to-mesh distance, broad-phase collision, CCD | high | clearances, large assemblies, motion sweeps |
| SDF / voxelisation | very high | whole-part audit (thin walls, cavities, blocked channels, access) |
| Vertex transforms over many poses | very high / high | thousands of mechanism poses, assembly paths |
| Batch variant / Monte Carlo evaluation | very high / high | `variants`, tolerance sampling, orientation search |
| FEM assembly, sparse solvers | high / very high | FEA, modal, thermal (through external solvers first) |
| Mesh Boolean CSG | conditional | stays on Manifold/CPU |
| JSON, receipts, HMAC, CLI | none | never |

Proposed crates, only when a gate opens:
- `scad-compute` interface with a `-cpu` reference backend plus `-wgpu` and `-cuda` backends;
- `scad-spatial`, `scad-sdf`, `scad-voxel`, `scad-kinematics`.

One shared geometry/BVH/GPU-buffer set per validation session, not one per checker. Stack candidates ◇: `wgpu` +
WGSL (portable, includes Apple), `cudarc` (CUDA, cuSPARSE, cuSOLVER), OptiX, and a `rayon` CPU fallback.

### 5.2 Evidence from the literature
"Scalable and Conservative Continuous Collision Detection for GPU" (arXiv 2112.06300) ◇:
- Scenes of about 50 k to 500 k primitives.
- About 3.1–11.5× faster CCD and 1.1–4.5× faster end-to-end inside IPC examples.
- Box-transfer cost was negligible in those experiments.
- Finite-precision correctness depends on hardware and compiler; passing its exact-reference dataset is not a
  proof.

None of this was measured on small OpenSCAD mechanisms, Apple integrated GPUs, a broad-phase-only filter with CPU
final verdicts, or scad-check's warm-cache path. Report B's "10–50×" has no source.

### 5.3 Proof obligation
A pre-filter may discard a pair, pose or variant only when **outward-rounded** bounds prove it irrelevant. Padding
covers f32 rounding plus representation error (pitch, tessellation deviation); everything not excluded goes to the
CPU f64 checker. This is a proof obligation documented per kernel, not just a regression-test target. Reductions
must be deterministic, or must not influence the verdict.

### 5.4 Break-even measurement
T_hybrid = T_prepare + T_upload + T_gpu_filter + T_download + T_cpu_surviving_pairs, compared with an optimised CPU
broad/narrow phase on real user models, in both cold and warm-cache runs.

### 5.5 Entry gates (all must hold before any backend ships)
1. After caching and CPU optimisation (v1.8 verdict cache, v2.0 cascade), eligible geometry work is more than half
   of validation wall time on real workloads, measured from the result-JSON `timings`.
2. A prototype reaches at least 2× **end-to-end** speed-up on that workload class, including transfers and CPU
   confirmation.
3. Zero false-negative exclusions on analytic, near-degenerate and adversarial corpora (the R6 rule applies to the
   filter), with the rounding/enclosure rationale written down.
4. A complete CPU fallback, and CI that runs both paths on Linux and macOS.

If a gate fails, the backend does not ship. That is a valid outcome.

### 5.6 Hardware reality (2026-12)
- The Mac mini has no CUDA, so only `wgpu`/Metal works there, and f64 is weak or emulated (`SHADER_F64` is limited;
  f64 can be 16–64× slower ◇).
- The p340 GPU is limited. CUDA is available only on the work PC.
- Today's models are small (5 k–50 k triangles ◇). For them, CPU BVH plus caching likely beats GPU launch and
  transfer cost; the 2026-12-03 measurement found process launches, not geometry, to be the bottleneck.
- A dense 1 m³ grid at 1 mm is 10⁹ voxels, 4 GB per f32 field, so sparse grids or octrees are needed.

### 5.7 Staged plan (each stage gated by §5.5)
- **G0 Measure:** profile `gear_reduction` and the R4 reference designs with timings. Find which CPU check
  dominates after caching.
- **G1 Compute foundation:** `scad-compute` trait, CPU reference backend and parity harness, no GPU yet.
- **G2 Broad-phase pre-filter:** `wgpu` AABB/OBB or swept-volume culling for motion sweep, CCD and batch variants.
  The proof obligation is documented per kernel.
- **G3 SDF/voxel audit:** GPU voxelisation for the whole-part audit, with conservative cell classification and CPU
  confirmation of every finding near a limit.
- **G4 Simulation:** GPU sparse solvers only through an external solver adapter (CalculiX or another solver), with
  the same benchmarks and convergence rules as the CPU path. No in-house GPU FEA/CFD.
- **Not planned:** distributed validation (only after one machine is shown to be the bottleneck); GPU CFD and
  topology optimisation (separate products, `VISION.md` "Later").

## 6. Ranked sequence v2.1 → v3.0
Version numbers are sequencing labels, not dates. Each row is split into one- or two-week increments.

| Release | Deliverable | Entry gate (measure first) |
|---|---|---|
| v2.1 | D1 freshness manifest and D2 trusted approval core | v2.0 approval artifacts frozen; every approval-affecting input and status transition inventoried |
| v2.2 | D3 adversarial benchmark and D4 assurance records | frozen v2.0 run on fresh challenge cases; false approvals/rejections and manual review time measured |
| v2.3 | D5 inspection plans and D6 uncertainty-complete flatness; D7 QIF if a consumer exists | repeat measurements on identified specimens; registration and measurement variation quantified |
| v2.4 | D9 bounded analytic tolerance checks; D8 calibration pilot; D10 search boundary | recurring fit/clearance problems identified; nominal, sampled and exact analytic extrema compared; holdout coupons exist |
| v2.5 | D11 CadQuery adapter | demand threshold met (§D11); setup failures measured |
| v2.6 | One D12 physics recipe | a real design decision blocked by current physics; sourced data and references found |
| v3.0 | A neutral, portable, multi-front-end evidence contract | third parties re-verify on at least two front-end paths; at least ten external design attempts ◇ (heuristic) |
| any time, gated | §5 GPU stages G0–G4 | §5.5 gates |

Adoption work starts at v2.1, not after v3.0:
- watch a fresh-machine install;
- watch someone write requirements without coaching;
- record the time to the first useful rejection;
- log every verdict the user cannot understand or act on;
- keep a public list of known limitations.

## 7. Rejected or deferred
- A multi-agent platform or plugin marketplace: no users to integrate.
- SysML v2 / SACM adapters: lightweight traceability is enough until a recipient requires them.
- A GUI CAD editor, or the viewer as a product.
- A general parameter optimiser beyond D10.
- Distributed validation.
- Publishing every crate (only when an external consumer exists).
- General CFD, topology optimisation or thermal-process simulation.
- General in-situ AM quality verdicts.
- Similarity metrics (Chamfer, IoU) as a basis for PASS.
- Treating FORM/SORM or surrogate predictions as proof.
- Windows "support" through an installer alone (needs CI and tested external tools; currently out of scope by
  `NEXT.md` §0).
- Enterprise digital-thread positioning (PolyWorks and similar products already cover this ◇).
- Claiming standards compliance (ISO 14253-1, ASME V&V 10/20/40, NASA-STD-7009B) without the normative text having
  been read.

## 8. Owner decisions (open)

| Decision | Proposed default |
|---|---|
| Primary user | agent-assisted mechanical builders and small hardware teams |
| Primary promise | re-verifiable, scoped engineering evidence (not certification) |
| Product form | open-source CLI/MCP engine; artifact-first integrations; offline verifier |
| Licence | permissive core (currently MIT), after a dependency audit |
| Approval authority | humans approve requirements and releases; agents only propose |
| Privacy | local by default; no upload without explicit consent |
| Commercial experiment | paid integration or qualified-workflow pilot before any hosted service |
| v3.0 definition | portable multi-front-end evidence contract, not maximum feature breadth |

## 9. Unverified claims register
Recheck these against the primary source before relying on them:
- CADEngBench "22 of 435 matched cases changed verdict away from the default parameter" (arXiv 2608.09296) ◇.
- GPU CCD speed-ups 3.1–11.5× and 1.1–4.5× (arXiv 2112.06300) ◇.
- FORM vs SORM order-of-magnitude difference (OpenTURNS example) ◇.
- Kani floating-point over-approximation ◇.
- IBEX licence LGPL-3.0 ◇.
- wgpu f64 16–64× slower ◇.
- 2.69 GB peak RSS for a 2 M-vertex PLY (job 123 input) ◇.
- PolyWorks QIF MBD import ◇.
- Zoo/Onshape prices ◇.

## Change log
- 2026-12-12: created from three deep-research reports (A, B, C; §2) and the vault note "scad-rust GPU CAE vizija"
  (§5). Nothing in this file is scheduled.
