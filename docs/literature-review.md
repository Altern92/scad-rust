# Literature review: verifying AI-generated CAD models

*scad-rust project documentation. Status as of 5 December 2026. Maintained by hand; agents must not edit it without
re-running the checks in §2.3.*

## Abstract

scad-rust checks OpenSCAD models and assemblies (collisions, motion, fits, printability, fasteners, strength) and
returns a verdict with a fixed exit-code contract. This review collects the published work that the roadmap
(`NEXT.md`, `VISION.md`) relies on and states, for each item, what the source actually shows and how far it carries
over to scad-rust. Twelve recent papers were read in full or in their relevant sections; a further six were checked
only for bibliographic metadata; standards and textbooks are listed with their designation but were not checked. Four
findings shape the roadmap. First, current benchmarks of AI CAD generation measure whether code compiles and whether
the shape is close to a reference, and the newer ones add executable tests, simulation and assembly checks; none of
them makes "not checked" a separate outcome from "passed", which is scad-rust's core rule. Second, robust geometry
needs exact or filtered predicates, not tolerance tweaking. Third, inside/outside and thickness queries on imperfect
meshes are well served by generalized winding numbers and ray-based measures. Fourth, continuous collision detection
has a public benchmark with ground truth, which gives scad-rust a ready-made way to test its own motion checks.

## 1. Introduction

Large language models now write parametric CAD code (OpenSCAD, CadQuery). A model that renders is not a model that
works: parts can collide, fits can be wrong, walls can be too thin to print, and a mechanism can bind half-way through
its motion. scad-rust is a command-line verifier for this gap. Its design rules are written in `NEXT.md` §0: a check
that did not run is never reported as PASS; every gate has a negative case; every number a verdict depends on has a
stated source.

This review answers three questions:

- **Q1.** How is AI-generated CAD evaluated in the literature, and what does that miss?
- **Q2.** Which geometric and numerical methods are robust enough for a verifier whose PASS must be trustworthy?
- **Q3.** Which engineering models, data and validation practices does a later physics layer need?

## 2. Method

### 2.1 Sources

The review started from an external, AI-assisted overview of the repository (kept in the maintainer's notes, not in
this repository) and twelve PDF files the maintainer supplied. Further sources were added where the roadmap cites them
(the formula catalog in [formulas.md](formulas.md), the robust-geometry and tolerance items in `VISION.md`). No
systematic database search was run; this is a narrative review aimed at engineering decisions, not a systematic
review.

### 2.2 Inclusion

A source is included when a roadmap item depends on it: a method scad-rust will implement, a benchmark it can run
against, a data source a verdict will use, or a practice its validation records will follow.

### 2.3 Verification of each source

Every entry in the reference list carries one of three marks.

| Mark | Meaning |
| --- | --- |
| ✓ PDF | Title, authors and venue checked on the first page of the PDF; every claim and number quoted here was found in the PDF text. |
| ✓ meta | Authors, year, title, venue, volume and pages checked against Crossref or the arXiv API on 5 December 2026. Statements about content go no further than the title. |
| ◇ | Not checked: cited as given in the formula catalog or the external overview. Edition and year are not confirmed. |

Numbers quoted from papers were matched against the extracted PDF text (macOS PDFKit) by string search. The reference
list was checked so that every in-text citation has an entry and every entry is cited
(`check_citations.py` from the maintainer's literature-research toolkit).

## 3. Results

### 3.1 Benchmarks for AI-generated CAD

Alrashedy et al. (2025) introduce CADPrompt, 200 natural-language prompts with expert-annotated CAD scripts, and
CADCodeVerify, which lets a vision-language model inspect renders of its own output and correct the code. Applied to
GPT-4, it gave a 7.30 % reduction in point-cloud distance and a 5.5 % improvement in compile rate. The feedback loop is
visual and the verifier is the same kind of model that wrote the code.

Singh et al. (2026) ask the question in their title: CAD that looks right may not work. CADEngBench evaluates 300
parametric parts, each used for one zero-to-CAD task and one editing task, with checks for B-rep validity,
manufacturability, parameter-family perturbations, functional edits and matched linear-static FEA in CalculiX; a second
track evaluates 150 body pairs on joint retrieval, face and edge grounding, joint frames and kinematic verification.
Eight multimodal, code-capable models were evaluated.

Zhang et al. (2026) provide BenchCAD, 17,900 execution-verified CadQuery programs across 106 industrial part families,
released under CC-BY-4.0. Zhou and Jacobson (2016) provide Thingi10K, a dataset of 10,000 models for 3D printing that
later geometry papers use as a stress test (Cherchi et al., 2020).

**What carries over.** These benchmarks supply cases scad-rust can run against: BenchCAD's part families as clean
controls, CADEngBench's assembly pairs as joint and kinematics cases, Thingi10K's meshes as hostile STL input. What
they do not supply is the distinction scad-rust needs: a check that could not run (missing solver, unreadable input,
resolution too coarse) must be reported apart from a pass. scad-rust uses these datasets as files only, without their
Python tooling (`NEXT.md`, external benchmark subset).

### 3.2 Test-based and rule-based verification

Mallis et al. (2026) propose CADTestBench, a test-based benchmark built on CADTests: executable tests per prompt that
verify whether a generated model satisfies the geometric and topological requirements of the prompt. They also show
that the tests can guide generation. Their use of mutation score to judge how good a test suite is matches what
scad-rust already does for its own checkers (R2 in `NEXT.md`); their per-project test file is the model for the
planned `scad-check test`.

Lee et al. (2026) turn unstructured design documents into CAD-verifiable rules: they extract design variables and
requirements, map document variables to standard parameters with a Sentence-BERT similarity model and a codebook, write
the requirements as symbolic expressions, and organise the rules in three layers based on a reinterpretation of the
Requirement–Applicability–Selection–Exception (RASE) structure. scad-rust adopts the RASE fields for its requirement
records (what is required, when it applies, which features it selects, documented exceptions) but not the language-model
mapping step: a verifier should not depend on a similarity score to decide which rule applies.

Maier et al. (2026) automate the assessment of metal parts for additive manufacturing by evaluating the complete
orientation sphere and scoring manufacturability, adaptation effort, cost and complexity for PBF-LB/M and DED-Arc/M.
Their per-facet, ray-based wall-thickness and gap measures (§3.4.2 of the paper) are the relevant part for scad-rust's
printability checks; the cost model is out of scope.

### 3.3 Robust geometric computation

Floating-point geometry fails in ways that matter for a verifier: an orientation test can return the wrong sign for a
nearly degenerate triangle, and a Boolean can produce a mesh that is not closed. Shewchuk (1997) gives adaptive-precision
predicates that return the exact sign at close to floating-point speed. Cherchi et al. (2020) build mesh arrangements on
floating-point arithmetic with exact predicates and resolve the self-intersections in the 4,408 intersecting meshes of
Thingi10K. Cherchi et al. (2022) extend this to interactive mesh Booleans, with an average speed-up of more than 5× on
one stage of their pipeline. Lévy (2025) goes further and uses exact predicates, exact constructions and combinatorial
reasoning for mesh CSG, demonstrated on Booleans totalling 30 million facets.

**What carries over.** Orientation and in-circle tests in scad-rust should use exact predicates (the `robust` crate
implements Shewchuk's), and every place where a tolerance currently hides a degenerate case should be listed
(`VISION.md`, robust predicates). Full exact Booleans are a larger step and stay in `VISION.md`.

### 3.4 Inside/outside queries, winding numbers and thickness

Jacobson et al. (2013) define the generalized winding number, which classifies points as inside or outside even for
meshes with holes, self-intersections or non-manifold parts. Barill et al. (2018) extend it to triangle soups and point
clouds with a hierarchical evaluation that gives up to 1000× speed-up on large triangle soups. For scad-rust, which
receives STL from OpenSCAD and from users, the winding number is a better inside test than ray parity on imperfect
input, and it gives a natural INCONCLUSIVE band: a winding value far from both 0 and 1 means the mesh is ambiguous at
that point. Ray-based thickness (Maier et al., 2026) complements the voxel-based drain and wall checks.

### 3.5 Collision detection along a motion

scad-rust's `motion-sweep` samples poses. Sampling can miss a collision between samples. Wang et al. (2021) built a
benchmark of 60 million vertex-face and edge-edge queries with ground truth and proposed an inclusion-based algorithm
(Tight Inclusion) that is conservative: it never reports "no collision" when one exists. Its cost is about 3× the fastest
inexact methods. Two results matter here: a conservative CCD is affordable, and there is a public ground truth against
which scad-rust's own staged CCD (`VISION.md`, CCD-1 to CCD-4) can be tested.

### 3.6 Mass properties

Mirtich (1996) gives closed-form volume, centroid and inertia integrals for polyhedra. These are the reference formulas
for scad-rust's mass checks (MASS-011 to MASS-016 in [formulas.md](formulas.md)); analytic solids (cube, cylinder,
sphere) serve as tests.

### 3.7 Tolerance analysis

Desrochers et al. (2003) apply a unified Jacobian–Torsor model to tolerance analysis, combining the kinematic chain of a
mechanism with the small-displacement torsors of each tolerance zone. This is the basis for 3D tolerance stacks in
`VISION.md`. Worst-case and root-sum-square 1D stacks (TOL-009 and TOL-010) come first; tolerance zone definitions
follow ISO 1101 and ASME Y14.5, and fit limits follow ISO 286-1 (◇, not checked).

### 3.8 Material models and credibility of simulations

Tröger et al. (2024) identify orthotropic material properties of additively manufactured polymers, with uncertainty
quantification and validation. For scad-rust this means two things: a printed part is not isotropic, and an orthotropic
stiffness matrix must be checked for positive definiteness before use (ORTHO-004). For simulation credibility the
roadmap follows NASA-STD-7009B and ASME V&V 10 (◇, not checked): code verification, solution verification, validation
and uncertainty quantification are reported separately, and a FEA PASS does not claim all four (`NEXT.md`, P66).
Measurement uncertainty follows the GUM, JCGM 100, and its Monte Carlo supplement, JCGM 101 (◇).

### 3.9 Testing the verifier itself

A verifier can be wrong in ways no reference answer reveals. Chen et al. (2018) survey metamorphic testing, which checks
relations between outputs instead of exact outputs: translating an assembly must not change its collisions, scaling by
k must scale volume by k³. scad-rust's H5 item lists such relations. Mutation testing (R2, H4) and the CADTests idea
(Mallis et al., 2026) check the tests themselves.

## 4. Implications for the roadmap

| Finding | Source | Roadmap item |
| --- | --- | --- |
| "Not checked" must be separate from PASS; benchmarks do not make that split | Alrashedy et al. (2025); Singh et al. (2026) | Exit-code contract (done); P66 evidence classes |
| Executable per-project tests, judged by mutation score | Mallis et al. (2026) | Project tests (`scad-check test`); R2, H4 |
| Requirement records with applicability, selection and exceptions | Lee et al. (2026) | Project tests; requirement coverage matrix |
| Exact orientation predicates | Shewchuk (1997); Cherchi et al. (2020); Lévy (2025) | `VISION.md` robust predicates |
| Winding-number inside test with an ambiguity band | Jacobson et al. (2013); Barill et al. (2018) | `VISION.md` winding numbers |
| Ray-based thickness and gap | Maier et al. (2026) | `VISION.md` printability |
| Conservative CCD with public ground truth | Wang et al. (2021) | `VISION.md` CCD-1..4 |
| Closed-form mass properties | Mirtich (1996) | Mass checks; [formulas.md](formulas.md) F04 |
| 3D tolerance stacks | Desrochers et al. (2003) | `VISION.md` Jacobian–Torsor |
| Orthotropic printed material, positive-definite check | Tröger et al. (2024) | `VISION.md` orthotropic materials |
| Metamorphic relations | Chen et al. (2018) | H5 metamorphic tests |
| External case sets | Zhang et al. (2026); Singh et al. (2026); Zhou and Jacobson (2016) | External benchmark subset |

## 5. Limitations

- Narrative review. No systematic search, no screening protocol, no risk-of-bias assessment; relevant work may be
  missing, particularly on feature recognition (AAG-based methods) and assembly and disassembly planning, which the
  external overview mentioned but which were not checked here.
- Six sources were checked only for metadata (✓ meta). Statements about them go no further than their titles and widely
  known content and should be checked against the full text before a roadmap item depends on a specific number from
  them.
- Standards and textbooks (◇) were not consulted. Before a verdict depends on a coefficient from one of them, the
  edition and clause must be cited in the formula registry (see [formulas.md](formulas.md)).
- Several 2026 sources are preprints (arXiv) and may change.

## References

- Alrashedy, K., Tambwekar, P., Zaidi, Z., Langwasser, M., Xu, W., & Gombolay, M. (2025). Generating CAD code with vision-language models for 3D designs. *International Conference on Learning Representations (ICLR 2025)*. https://arxiv.org/abs/2410.05340 — ✓ PDF
- Barill, G., Dickson, N., Schmidt, R., Levin, D., & Jacobson, A. (2018). Fast winding numbers for soups and clouds. *ACM Transactions on Graphics, 37*(4), 1–12. https://doi.org/10.1145/3197517.3201337 — ✓ PDF
- Chen, T., Kuo, F., Liu, H., Poon, P., Towey, D., Tse, T., & Zhou, Z. (2018). Metamorphic testing. *ACM Computing Surveys, 51*(1), 1–27. https://doi.org/10.1145/3143561 — ✓ meta
- Cherchi, G., Livesu, M., Scateni, R., & Attene, M. (2020). Fast and robust mesh arrangements using floating-point arithmetic. *ACM Transactions on Graphics, 39*(6), 1–16. https://doi.org/10.1145/3414685.3417818 — ✓ PDF
- Cherchi, G., Pellacini, F., Attene, M., & Livesu, M. (2022). Interactive and robust mesh Booleans. *ACM Transactions on Graphics, 41*(6), 1–14. https://doi.org/10.1145/3550454.3555460 — ✓ PDF (arXiv 2205.14151), ✓ meta
- Desrochers, A., Ghie, W., & Laperrière, L. (2003). Application of a unified Jacobian–Torsor model for tolerance analysis. *Journal of Computing and Information Science in Engineering, 3*(1), 2–14. https://doi.org/10.1115/1.1573235 — ✓ meta
- Jacobson, A., Kavan, L., & Sorkine-Hornung, O. (2013). Robust inside-outside segmentation using generalized winding numbers. *ACM Transactions on Graphics, 32*(4), 1–12. https://doi.org/10.1145/2461912.2461916 — ✓ PDF
- Lee, H., Kim, J., Lim, S., & Mun, D. (2026). Design rule formalization from documented requirements for detailed 3D CAD model verification. *Scientific Reports, 16*, 36331. https://doi.org/10.1038/s41598-026-64993-9 — ✓ PDF
- Lévy, B. (2025). Exact predicates, exact constructions and combinatorics for mesh CSG. *ACM Transactions on Graphics, 44*(5), 1–27. https://doi.org/10.1145/3744642 — ✓ PDF
- Maier, O., Appelt, J., Ellsel, C., & Göhlich, D. (2026). Automated suitability assessment of metal parts for additive manufacturing. *The International Journal of Advanced Manufacturing Technology*. https://doi.org/10.1007/s00170-026-19392-9 — ✓ PDF
- Mallis, D., Wang, M., Karadeniz, A. S., Ricci, E., Kacem, A., & Aouada, D. (2026). Text-to-CAD evaluation with CADTests. arXiv preprint. https://arxiv.org/abs/2605.07807 — ✓ PDF
- Mirtich, B. (1996). Fast and accurate computation of polyhedral mass properties. *Journal of Graphics Tools, 1*(2), 31–50. https://doi.org/10.1080/10867651.1996.10487458 — ✓ meta
- Shewchuk, J. R. (1997). Adaptive precision floating-point arithmetic and fast robust geometric predicates. *Discrete & Computational Geometry, 18*(3), 305–363. https://doi.org/10.1007/PL00009321 — ✓ meta
- Singh, H., Dubey, A., & Amador Herrera, J. A. (2026). CADEngBench: It looks like CAD, but does it work? Evaluating parametric design, assembly reasoning, and physics simulation. arXiv preprint. https://arxiv.org/abs/2608.09296 — ✓ PDF
- Tröger, J., Steinweller, C., & Hartmann, S. (2024). Identification, uncertainty quantification and validation of orthotropic material properties for additively manufactured polymers. *Mechanics of Materials, 197*, 105100. https://doi.org/10.1016/j.mechmat.2024.105100 — ✓ meta
- Wang, B., Ferguson, Z., Schneider, T., Jiang, X., Attene, M., & Panozzo, D. (2021). A large-scale benchmark and an inclusion-based algorithm for continuous collision detection. *ACM Transactions on Graphics, 40*(5), 1–16. https://doi.org/10.1145/3460775 — ✓ PDF
- Zhang, H., Liu, K., Chen, M., Li, L., Yang, S., Peng, C., & Chen, H. (2026). BenchCAD: A comprehensive, industry-standard benchmark for programmatic CAD. arXiv preprint. https://arxiv.org/abs/2605.10865 — ✓ PDF
- Zhou, Q., & Jacobson, A. (2016). Thingi10K: A dataset of 10,000 3D-printing models. arXiv preprint. https://arxiv.org/abs/1605.04797 — ✓ meta

## Standards and textbooks (◇ not checked)

Cited by designation in the text and in [formulas.md](formulas.md). Edition, year and clause must be confirmed before a
verdict depends on them.

- Uncertainty: JCGM 100 (GUM); JCGM 101 (Monte Carlo supplement); NIST Technical Note 1297.
- Geometrical product specification: ISO 286-1, ISO 1101, ISO 5459, ISO 14405-1, ASME Y14.5.
- Simulation credibility: NASA-STD-7009B; ASME V&V 10.
- Machine elements: Shigley's Mechanical Engineering Design (Budynas and Nisbett); NASA RP-1228 (fastener design);
  ISO 898-1; VDI 2230; ISO 281 and ISO 76 (rolling bearings); SKF rolling-bearing catalogue; ISO 6336 and ISO 23509
  (gears); KHK gear technical reference.
- Fatigue testing: ASTM E466, ASTM E606, ASTM E1049.
- Steel structures and welding: EN 1993-1-8, EN 1993-1-9, AWS D1.1.
- Manufacturing and exchange: ISO 10303-242 (STEP AP242); ISO/ASTM 52900 and ISO/ASTM 52910 (additive manufacturing);
  Sandvik Coromant machining formulas.
- Safety of machinery: ISO 12100.
- Kinematics: Lynch and Park, *Modern Robotics*.
- OpenSCAD library: BOSL2.
