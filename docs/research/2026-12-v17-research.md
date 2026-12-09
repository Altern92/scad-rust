# v1.7 research — service access, fatigue and independent CalculiX comparison

Research date: 2026-12-09. Repository baseline: `0e111895aab359c4c3eaa658f77d0d4f3b4fea03` (main). ✓ means directly read primary-source text/code (including a mirror of the original text); ◇ means secondary, inaccessible, or a proposed engineering decision, not a verified requirement. Source keys below resolve to URLs or pinned repository links with short verbatim excerpts. Numerical test inputs explicitly labelled synthetic are not standards data. No code or implementation changes are proposed in this PR.

## 1. Summary

- ◇ Q1: implement a deterministic, explicitly declared service-state tool/hand-envelope sweep, including engagement, actuation and withdrawal; do not claim general ergonomic compliance. [R1,R3,R4,N1]
- ✓ Current insertion machinery is sampled and distinguishes unknown sweeps; reuse its query primitives but not the assembly contact exemptions wholesale. [R4]
- ✓ Historical hand and finger aperture dimensions are available; the defense handbook also gives task-specific screwdriver and Allen wrench openings. [M2,M3]
- ✓ Q2: Shigley 10th ed. Eqs. 6–13 through 6–16 are as stated; Dowling is Eq. 6–39 in §6–11, not §6–15. [S1,S2]
- ◇ Do not hard-code separate axial/torsion 1000-cycle fractions without a verified curve; avoid double-counting torsion's load factor with von Mises. [S1,S3]
- ✓ Q3: .dat element tensors are integration-point output, unlike the extrapolated nodal .frd; the existing adapter reads the latter. [C1,C2,R5]
- ◇ Compare only matching reductions, frames, units, regions and load states; make mismatch INCONCLUSIVE. [R2,R5,C1,C2]
- ◇ Open questions: exact current MIL-HDBK/ISO/VDI dimensional tables, mode-specific finite-life endpoints, and real-version parser fixtures. See §5.

## 2. Q1 — Service access

### 2.1 Repository anchors (read first)

- **R1 ✓** [VISION.md lines 114–125](https://github.com/Altern92/scad-rust/blob/0e111895aab359c4c3eaa658f77d0d4f3b4fea03/VISION.md#L114-L125): “maintenance items declared in the plan” and “assembly-insertion check can sweep”. Scope is the declared path, not autonomous maintenance planning.
- **R2 ✓** [result.schema.json lines 150–171](https://github.com/Altern92/scad-rust/blob/0e111895aab359c4c3eaa658f77d0d4f3b4fea03/scad-modeler/schema/result.schema.json#L150-L171): “INCONCLUSIVE” and “SAMPLED”; actual record verdict enum is PASS, FAIL, INCONCLUSIVE, NOT_APPLICABLE, ADVISORY; evidence includes PROVEN, BOUNDED, MEASURED, SIMULATED, SAMPLED, ESTIMATED, HEURISTIC, UNKNOWN. Required fields include id, check, checker_version, verdict, evidence_class, derived_from. If measured is non-null, value/unit/uncertainty/limit/sense are required. Literal NOT CHECKED is not a valid record verdict.
- **R3 ✓** [check_service_envelope.rs lines 40–49](https://github.com/Altern92/scad-rust/blob/0e111895aab359c4c3eaa658f77d0d4f3b4fea03/scad-modeler/rust/crates/scad-checks/src/check_service_envelope.rs#L40-L49): “Check that every field in an opted-in service-envelope table has a value.” Current check is a declaration completeness gate; absence of the Markdown file is an opt-out warning, not geometric evidence.
- **R4 ✓** [assembly_sequence.rs lines 839–925](https://github.com/Altern92/scad-rust/blob/0e111895aab359c4c3eaa658f77d0d4f3b4fea03/scad-modeler/rust/crates/scad-checks/src/assembly_sequence.rs#L839-L925), [976–999](https://github.com/Altern92/scad-rust/blob/0e111895aab359c4c3eaa658f77d0d4f3b4fea03/scad-modeler/rust/crates/scad-checks/src/assembly_sequence.rs#L976-L999): “Offset zero is the baseline contact state” and “EvidenceClass::Sampled”. Current implementation uses bounding-box travel, eroded moving geometry, contact/intersects/distance, steps of max(0.05 × smaller wall estimate, 0.001 mm), and separation > step/2 for clear samples. It generates an insertion record with geometry provenance. This is not a general tool pose planner.

### 2.2 Standards and maintainability methods

| Source | Directly verified scope and use | Limitation |
|---|---|---|
| **M1 ✓** [DLA MIL-STD-1472 catalog](https://quicksearch.dla.mil/qaDocDetails.aspx?ident_number=36903), “general human engineering design criteria” | Active revision H, 2020-09-15, validation notice 2026-04-10. | H body not retrieved; do not label F values as H. |
| **M2 ✓** [MIL-STD-1472F](https://www.denix.osd.mil/soh/denix-files/sites/21/2016/03/02_MIL-STD-1472F-Human-Engineering.pdf#page=144), §5.9.9.4.1.2–3, Fig. 39, printed pp. 135–136; “Tool access dimensions”; “Arm and hand access dimensions” | Openings must fit the body parts, clothing, equipment and tools needed for the task; table-like Figure 39 verified visually. | Historical revision; project-specific adoption only. |
| **M3 ✓** [DOD-HDBK-791(AM)](https://quicksearch.dla.mil/Transient/0F37C86090414D358D43CEA49611AC08.pdf#page=59), Fig. 4-14, printed p. 4-13, “Access-Opening Dimensions” | Task-specific openings for operating tools; direct extracted figure text read. | Screenshot failed; not a current mandatory standard; transient link may expire. |
| **M4 ✓** [MIL-HDBK-470 catalog](https://quicksearch.dla.mil/qaDocDetails.aspx?ident_number=120647), “basic elements common to all sound maintainability programs” | Systems-level maintainability planning, task selection and integration. | A-revision body and numeric tables not verified. |
| **I1 ✓** [ISO 15534-1:2000](https://www.iso.org/standard/27559.html), “openings for whole-body access into machinery” | Whole-body opening sizing. | Publisher catalog only. |
| **I2 ✓** [ISO 15534-2:2000](https://www.iso.org/standard/30263.html), “Dimensions for access openings are based on the values for the 95th percentile” | Access openings use large body dimensions, reach uses small (5th percentile) dimensions; allowances for clothing, equipment and motion required. | Full dimensional clauses/Annex A not accessible; no numerical dimensions extracted. |
| **I3 ✓** [ISO 15534-3:2000](https://www.iso.org/standard/30264.html), “Anthropometric data” | Body measurement inputs, not by themselves work envelope sizes. | Publisher catalog only; draft revisions exist, not adopted here. |
| **V1 ✓** [VDI 2246 Blatt 1](https://www.vdi.de/en/home/vdi-standards/details/vdi-2246-blatt-1-designing-maintainable-engineered-products-basic-principles), “require a considerable amount of maintenance” | Maintainability integrated into development of new designs and variants. | Full guideline not available. |
| **N1 ✓** [NASA-STD-3001 Vol. 2](https://www.nasa.gov/wp-content/uploads/2025/05/nasa-std-3001-vol-2.pdf), extracted revision E §9.7.4.4 V2 9047: “Physical work access envelopes shall accommodate the crew, required tools”; rendered PDF revision F p. 186 §9.7.2.4 V2 9050: “tool clearances for tool installation and actuation” | Design for installation and use, not merely reach; account for PPE. | Server returned differing revisions in text vs image; cite separately, not interchangeable. |

◇ Proposed design-for-maintenance/disassembly method: list each replaceable item and service task; define prerequisites, required tool, engagement and operation, then removal/reinstallation with the hand or fixture. Prioritize critical and frequent tasks. This is an engineering workflow, not an assertion of MIL/ISO certification. [M4,N1] NASA's explanatory [OCHMO-TB-036](https://www.nasa.gov/wp-content/uploads/2023/12/ochmo-tb-036-design-for-maintainability.pdf#page=14) p. 14 (extracted text only) also identifies “Priority of Access”; it explicitly is guidance, not a substitute for requirements.

### 2.3 Numeric reference openings — millimetres, not universal tool defaults

All values below are read directly from the stated figure, not computed from another paper. The historical figures describe particular motions and hand configurations; A/B are figure-specific opening spans, not shaft diameter, radial air gap, or arbitrary interchangeable axes.

| Task | Source location and short excerpt | Dimensions / conditions |
|---|---|---|
| ✓ Common screwdriver, hand turning through 180° | [M3 Fig. 4-14 p. 4-13](https://quicksearch.dla.mil/Transient/0F37C86090414D358D43CEA49611AC08.pdf#page=59), “Using Common Screwdriver” | A=107 mm, B=117 mm; 180° hand motion. |
| ✓ Allen-type (hex) wrench, turning through 60° | [M3 Fig. 4-14 p. 4-13](https://quicksearch.dla.mil/Transient/0F37C86090414D358D43CEA49611AC08.pdf#page=59), “Using Allen-Type Wrench” | A=122 mm, B=155 mm; 60° motion. |
| ✓ Empty hand to wrist, without visual access | [M2 Fig. 39 p. 136](https://www.denix.osd.mil/soh/denix-files/sites/21/2016/03/02_MIL-STD-1472F-Human-Engineering.pdf#page=144), “Empty hand, to wrist” | Bare flat 55 × 100 mm or diameter 100 mm; rolled square 95 × 95 mm or diameter 95 mm; glove/mitten 100 × 150 mm or diameter 150 mm. |
| ✓ Reach to elbow, light clothing | M2 Fig. 39, “Arm to elbow” | 100 × 115 mm. |
| ✓ Finger access to first joint, push button | M2 Fig. 39, “Push button access” | Bare diameter 32 mm; gloved diameter 38 mm. |
| ✓ Two-finger twist (grip) | M2 Fig. 39, “Two finger twist access” | Object plus 50 mm bare or plus 65 mm gloved (total addition, not per side). |

◇ Arithmetic / synthetic illustration [M2,M3]: a round 20 mm knob with the two-finger twist rule needs 20+50=70 mm bare or 20+65=85 mm gloved total opening; symmetric bare radial addition 50/2=25 mm, gloved 65/2=32.5 mm. An illustrative 110 × 120 mm opening exceeds the screwdriver figure by 110−107=3 mm and 120−117=3 mm in the corresponding axes, but falls short of the Allen wrench example by 122−110=12 mm and 155−120=35 mm. Aperture fit alone says nothing about reach depth or hidden obstacles. No interpolation or inch conversion used; source millimetre values retained.

◇ Implementation policy [M2,M3,I2,N1]: use actual tool geometry (supplier dimensions or user-provided mesh), hand/PPE envelope and required motion as input. Historical dimensions may be named opt-in profiles with revision/figure/task provenance, not hard-coded universal values. Do not silently substitute T-handle dimensions for an L-key, a push-button diameter for a grip, or assume a tool fits because its shaft passes.

### 2.4 Research and CAD precedents

1. **◇** [A Framework for Representing and Computing Tool Accessibility, ASME DETC97/DFM-4323](https://doi.org/10.1115/detc97/dfm-4323), abstract search excerpt “An A-cone (accessibility cone) represents the set of all directions”. Full page inaccessible; concept is candidate direction pruning, not proof of a finite tool volume fitting.
2. **◇** [An Approach for Tool Accessibility Evaluation for Multi-axis Machining Models](https://www.tandfonline.com/doi/abs/10.1080/16864360.2007.10738558), abstract search excerpt “determination of appropriate tool approach directions and set-ups”. Full article not read; use as follow-up for orientation-space analysis.
3. **◇** [Automated Contact and Non-Contact Constraint Generation for Disassembly Feasibility and Planning, Procedia CIRP 80 (2019)](https://www.sciencedirect.com/science/article/pii/S2212827119300824), abstract search excerpt “contact and non-contact disassembly interferences”. Full page inaccessible; motivates blocker matrix plus non-contact obstacles.
4. **✓** [Tian et al., Assemble Them All, SIGGRAPH Asia 2022, official repo](https://github.com/yunshengtian/Assemble-Them-All), [DOI](https://doi.org/10.1145/3550454.3555525): README read, “assembly-by-disassembly principle and physics-based simulation”. Removal paths can be reversed for assembly under the same rigid geometry assumptions. Do not copy its solver or claim runtime validation here.
5. **✓** [IDEALLab/AssembleX](https://github.com/IDEALLab/AssembleX), README read, “require during planning that the tool fits on each part without colliding”. Its seq-tool-check option is directly relevant to state-dependent tools. Its VLM tool selection is not an authoritative requirement; our checker should take explicit declarations.
6. **✓** [jgaarsdal/PhysicsAssemblyPlanner](https://github.com/jgaarsdal/PhysicsAssemblyPlanner), README read, “precise collision detection using Signed Distance Fields (SDF)”. A separate Unity implementation of assembly-by-disassembly; useful as a reference, not independent validation of scad-rust.

◇ Recommendation [R4, precedents 1–6]: an accessibility cone can provide candidate directions; a witness consisting of the full rigid-tool motion and clearance interval is stronger. No need for unconstrained motion search for v1.7.

### 2.5 Minimal implementation design (proposal, not existing schema)

◇ [R1,R2,R3,R4,N1] Keep the service envelope completeness check; add structured maintenance declarations to the existing plan or a referenced JSON file. Do not parse a natural-language tool description into a requirement. Suggested conceptual example (all dimensions and names synthetic; no schema edits in this report):

```json
{
  "maintenance_items": [{
    "id": "filter-cap",
    "part": "cap",
    "service_state": {"removed_parts": ["cover"]},
    "tool": {"type": "screwdriver", "mesh": "tools/driver.stl",
             "hand_envelope": "tools/driver_grip.stl"},
    "target": {"point_mm": [0,0,0], "axis": [0,0,1]},
    "paths": [{
      "approach": {"direction": [0,0,-1], "length_mm": 80},
      "actuation": {"kind": "rotation_envelope",
                    "mesh": "tools/driver_turn.stl"},
      "withdrawal": {"reverse_approach": true}
    }],
    "min_clearance_mm": 1,
    "allowed_contact": {"part": "cap", "tool_region": "tip",
                        "phase": "engagement"},
    "source": "designer-declared tool and task"
  }]
}
```

◇ Input contract [R1,R3,N1]: stable item/part IDs, positioned geometry and mesh digest, right-handed frame and millimetres, finite normalized direction (reject zero), explicit pose with roll orientation for asymmetric tools, start outside the service-state assembly, end at target, nonnegative tolerance and clearance, tool model provenance and hand/PPE assumptions. Define allowed contact by designated surfaces/regions and phase, not whole-part exceptions. For removable parts, declare a separate path carrying the part plus grasp envelope. Verify prerequisite cover-removal paths; do not merely delete blockers based on an unverified list. Include both approach and operation; withdrawal can be exact reverse only when obstacles and carried geometry are unchanged.

◇ Algorithm [R4,N1, precedents 4–5]:

- Reuse positioned meshes, broad-phase bounds, narrow-phase distance/intersects/contact and budget handling from assembly sequence. Use full tool and grip envelope, not the assembly eroded proxy unless its approximation is explicitly bounded. Check initial and final poses, engagement orientation, and all path segments against all service-state obstacles. Treat target as obstacle except the declared tip interface; handle cannot disappear inside target.
- For straight fixed-orientation translation parameterized by arc length s, define clearance d(s) as minimum Euclidean separation of the moving closed tool solid from forbidden obstacle solids, with collision separately tested. Derivation: translating by distance h moves each tool point by at most h; triangle inequality gives |d(s+h)−d(s)|≤h for separation. Thus endpoint samples at interval Δ give lower bound min(d_i,d_{i+1})−Δ/2 on the segment. With declared mesh/query error ε, subtract ε as well. This is a proposed mathematical bound conditional on valid closed geometry, reliable distance and complete endpoint coverage, not an empirically validated oracle. [R4 distance guard]
- Synthetic arithmetic: endpoints d=2.0 and 1.8 mm, Δ=0.4 mm, ε=0.1 mm, required c=1.0 mm: lower=min(2.0,1.8)−0.4/2−0.1=1.5 mm ≥1.0, certified margin 0.5 mm. If lower is insufficient, subdivide; if a sample's separation plus ε is below c, or forbidden intersection is established, FAIL that path. If budget/precision runs out, INCONCLUSIVE, never PASS. For touching and c=0, require robust collision semantics; no unbounded erosion.
- Actuation: use declared conservative union of tool+hand occupied volumes during motion, or discrete poses with a displacement bound. For a rotation through θ about fixed axis with maximal radius R, displacement ≤ R|θ| by arc-length bound; synthetic R=30 mm, θ=0.1 rad, bound=3 mm. A full-turn cylinder can be safe but overly restrictive: a collision of an over-approximate envelope alone is INCONCLUSIVE for the real tool unless the envelope itself is the explicitly required keep-out. Do not infer arbitrary rotation from translation-only checks.
- Track each witness path, blocker part, segment, sample count, minimum sample clearance and lower/upper interval, approximation and source hashes. Across alternative paths PASS if any witness is established, FAIL if every declared alternative is conclusively blocked (not “all possible paths”), otherwise INCONCLUSIVE. Aggregate required items by conjunction. No required item may silently opt out.

◇ Records [R2,R4]: stable id such as `service-access/filter-cap/approach`; check `service-access`; checker_version; derived_from including plan/tool/obstacle hashes and solver method; verdict; evidence_class. Use MEASURED for directly queried clearance with sampling honestly characterized, SAMPLED for sample-only evidence, BOUNDED if validated interval supports whole-path result; ESTIMATED for ergonomic surrogate dimensions, not a measured human capability. Record a minimum-clearance sample with measured.value in mm, measured.limit in mm, sense=at_least and uncertainty interval when available; the actual lower bound determines verdict. If no valid number, use measured=null and UNKNOWN, INCONCLUSIVE. For collision, separate verdict-only record with witness; do not invent a negative distance. Keep explanatory phase/blocker and source details in schema-compatible resolve/assumptions/derived_from. For a missing required declaration or invalid direction, usage error or INCONCLUSIVE per existing CLI conventions; never emit literal NOT CHECKED as schema verdict. The old optional service-envelope warning must not stand in for maintenance evidence.

◇ Leave out [R1,R4,N1]: general six-DOF path discovery, articulated human biomechanics, torque/strength/time prediction, automatic tooling inference, cable/hose flex, deformable snaps, thermal/electrical safety, full anthropometric certification, and arbitrary dynamic disassembly sequences. These require additional inputs and validation.

## 3. Q2 — Shigley, Mechanical Engineering Design, 10th edition

Primary book text: Richard G. Budynas and J. Keith Nisbett, Shigley's Mechanical Engineering Design, 10th ed., McGraw-Hill, 2015. The original book text was read from a mirrored PDF extraction; attempts to retrieve screenshots failed. Page references refer to printed book pages, not PDF indices.

**S1 ✓** [§6–8, pp. 292–294, Fig. 6–18, Eqs. 6–13–16](https://www.mechfamily-ju.com/storage/images/files/file_1731443577xeDvd.pdf#page=316), excerpt “unless actual data is available”. Fig. 6–18 is a steel fatigue fraction derived with rotating-beam endurance baseline; for Sut <70 kpsi use f=0.9, and the graph covers 70–200 kpsi with f dependent on Sut. It is not a single universal 0.9 or 0.75. Example 6–2 uses Sut=90 kpsi and f≈0.86. §6–8 recommends the figure for the component even when its endurance limit is modified; no separately tabulated axial or torsion 1000-cycle fraction was found in the inspected text.

**S3 ✓** [§6–9, p. 298, Eq. 6–26](https://www.mechfamily-ju.com/storage/images/files/file_1731443577xeDvd.pdf#page=321), and [§6–14, pp. 325–326](https://www.mechfamily-ju.com/storage/images/files/file_1731443577xeDvd.pdf#page=349), excerpt “only for pure torsional fatigue loading”. The load factors are bending 1, axial 0.85, torsion 0.59; these correct the endurance endpoint, not independently established 1000-cycle fractions. For combined loading use bending endurance factors, von Mises for shear, and divide alternating axial component by 0.85 as in Eq. 6–55. Pure torsional formulation uses shear quantities (see p. 340 summary and Eq. 6–54, S_su=0.67 Sut). Do not apply 0.59 and sqrt(3) to the same pure shear fatigue criterion without a consistent derivation.

**◇** [Iowa State lecture 24](https://www.engineering.iastate.edu/~gkstarns/me325/lecture24.pdf#page=2), search excerpt “approximately 0.75 S_ut” for axial at 1000 cycles. Not the requested tenth edition; lecture also uses different axial Marin factor. Screenshot/full source not read. No verified tenth-edition axial 0.75 rule or torsion-specific f was established. For v1.7 require declared mode-specific endpoint/material S–N data, or explicitly label a Shigley-based assumed curve ESTIMATED with its basis and limit its applicability; no invented torsion fraction. A normal-stress equivalent and a shear-stress curve are different domains. [S1,S3]

**R6 ✓** [metal_strength.rs lines 126–195](https://github.com/Altern92/scad-rust/blob/0e111895aab359c4c3eaa658f77d0d4f3b4fea03/scad-modeler/rust/crates/scad-checks/src/metal_strength.rs#L126-L195), “let se = ka * kb * kc * kd * ke * se0”; code selects loading-dependent kc and also forms von Mises-like amplitude and mean via hypot. Potential double penalty for pure torsion declared with tau_a: synthetic tau=100 MPa, equivalent amplitude sqrt(3)×100=173.205 MPa while kc reduces endurance to 0.59 of bending; relative to using shear 100 with shear endurance 0.59 Se_b, ratio of demand is 173.205/100=1.73205. This is an implementation review finding, not a code edit or validation run. Audit load combinations and input meaning before adding life. [S3,R6]

### 3.1 Equation numbers and independent arithmetic

✓ [S1] Correct: (6–13) S_f=a N^b; (6–14) a=(f Sut)^2/Se; (6–15) b=−(1/3) log10(f Sut/Se); (6–16) N=(σ_rev/a)^(1/b). N is cycles, not reversals; σ_rev is completely reversed equivalent amplitude. Derive: log10(f Sut)=log10(a)+3b; log10(Se)=log10(a)+6b. Subtract: 3b=log10(Se)−log10(f Sut); substitute: a=(f Sut)^2/Se. Invert S_f=aN^b for N. Require positive inputs and f Sut>Se for decreasing curve. Do not extrapolate beyond 10^3–10^6 without a declared model.

✓ Independent recomputation of book Example 6–2 [S1], inputs Sut=90 kpsi, Se=0.5×90=45 kpsi, f≈0.86:
- f Sut=0.86×90=77.4 kpsi; a=77.4²/45=5990.76/45=133.128 kpsi.
- b=−log10(77.4/45)/3=−log10(1.72)/3=−0.0785094823.
- N=10^3: 133.128×1000^b=77.4; N=10^6: 133.128×1000000^b=45 kpsi.
- At N=10^4: 133.128×10000^b=64.59985 kpsi.
- At σ_rev=55 kpsi: (55/133.128)^(1/−0.0785094823)=77614.1 cycles. Text gives 77500 using rounded coefficients; difference=114.1 cycles (~0.147%=114.1/77500×100). Not an independent material measurement.

◇ [R1,S1] Implement log-space life calculation; below/endurance endpoint policy explicit (no finite value fabricated for infinite life), above 1000-cycle strength flag out-of-domain. A Goodman-equivalent amplitude should be based on a consistent mean correction and load domain, with separate first-cycle yield gate. Do not extrapolate aluminium from steel f or silently treat a supplied fatigue strength at a specified cycle count as a steel endurance limit.

### 3.2 Dowling mean stress

**S2 ✓** [§6–11, p. 310, Eq. 6–39](https://www.mechfamily-ju.com/storage/images/files/file_1731443577xeDvd.pdf#page=333), excerpt “as long as the material remains without plastic strain”. The requested §6–15 is not the Dowling location in the inspected edition. For nominal uniaxial extrema σ_max,o=σ_m,o+σ_a,o and σ_min,o=σ_m,o−σ_a,o, apply Kf to alternating stress; use σ_m=Kfm σ_m,o. For ductile pronounced-yield materials modeled elastic-perfectly-plastic:

- No local yield: Kfm=Kf when Kf |σ_max,o|<Sy.
- Local notch yield: Kfm=(Sy−Kf σ_a,o)/|σ_m,o| when Kf |σ_max,o|>Sy.
- Reversed plasticity/range case: Kfm=0 when Kf |σ_max,o−σ_min,o|>2 Sy.

These are the printed inequalities; the range case overlaps the second condition and must take precedence in an implementation. Equality, zero mean and compression-dominated extrema are not resolved by the printed strict inequalities alone. Do not extend the equation to arbitrary multiaxial, hardening, brittle or aluminium cases by assumption. Text recommends avoiding local plastic strain, or using the Dowling expressions/nominal mean approximation when unavoidable.

◇ Synthetic arithmetic [S2,R6]: Kf=1.5, Sy=300 MPa, nominal amplitude=80, mean=50 MPa. Kf max=1.5×130=195<300; local amplitude=120, mean=75 MPa. At mean=150, amplitude=80: Kf max=1.5×230=345>300; Kfm=(300−120)/150=1.2, local mean=180, local peak=120+180=300 MPa. At amplitude=220, mean=20: nominal range=440, Kf range=660>600, Kfm=0; local amplitude=330 MPa and yield is not waived. Zero mean avoids division (mean contribution zero); equality and compressive cases need a separately documented convention/test or INCONCLUSIVE. Source's simplified nominal mean approximation Kfm=1 is not universally conservative relative to every local-yield case. Existing first-cycle check should not be weakened. [S2,R6]

## 4. Q3 — CalculiX independent comparison

**R5 ✓** [calculix.rs lines 243–318](https://github.com/Altern92/scad-rust/blob/0e111895aab359c4c3eaa658f77d0d4f3b4fea03/scad-modeler/rust/crates/scad-checks/src/fea/calculix.rs#L243-L318), [319–412](https://github.com/Altern92/scad-rust/blob/0e111895aab359c4c3eaa658f77d0d4f3b4fea03/scad-modeler/rust/crates/scad-checks/src/fea/calculix.rs#L319-L412), [493–504](https://github.com/Altern92/scad-rust/blob/0e111895aab359c4c3eaa658f77d0d4f3b4fea03/scad-modeler/rust/crates/scad-checks/src/fea/calculix.rs#L493-L504): “CalculiX FRD has no displacement or stress field”. Existing adapter emits NODE FILE U and EL FILE S, reads DISP/STRESS .frd with fixed-width fields, filters corner nodes and excludes stress near load/fixed points; probe reduces by signed max among tied nearest nodes. .dat is currently diagnostic on failures, not parsed for comparisons. Internal solver [solve.rs lines 826–832](https://github.com/Altern92/scad-rust/blob/0e111895aab359c4c3eaa658f77d0d4f3b4fea03/scad-modeler/rust/crates/scad-checks/src/fea/solve.rs#L826-L832) contains “distance_to_singularity” at integration evaluation; inspect matching locations before comparing.

### 4.1 Quantities and requests

- **C1 ✓** [CalculiX 2.18 manual, EL PRINT](https://www.feacluster.com/CalculiX/ccx_2.18/doc/ccx/node266.html), “true (Cauchy) stress in structures” and “strains at the integration points”. S and E are integration-point tensor data in ASCII .dat. Use GLOBAL=YES to avoid local material axes. ELSET required; COORD can request integration coordinates for a physical exclusion/region.
- **C2 ✓** [CalculiX 2.18 manual, EL FILE](https://feacluster.com/CalculiX/ccx_2.18/doc/ccx/node265.html), “after extrapolation from the integration points”; [extrapolate.f lines 1059–1064](https://github.com/Dhondtguido/CalculiX/blob/3bc6885fd6077fe124380c6fd1c38bf9433c4246/src/extrapolate.f#L1059-L1064), “yn(j,i)=yn(j,i)/inum(i)”. .frd stresses are node-based, extrapolated and accumulated/averaged; do not equate their maxima with integration maxima.
- **C3 ✓** [NODE PRINT](https://feacluster.com/CalculiX/ccx_2.18/doc/ccx/node307.html), “sum of the reaction forces, concentrated loads” — U is nodal displacement, RF is external nodal force, not necessarily pure support reaction. RF includes distributed load contributions, excludes MPC forces per manual; transformed SPCs are a caveat. Use support set without coincident loading, global coordinates; TOTALS=YES also produces a total block. NSET required.
- **C4 ✓** [arpack.c lines 876–884](https://github.com/Dhondtguido/CalculiX/blob/3bc6885fd6077fe124380c6fd1c38bf9433c4246/src/arpack.c#L876-L884), “FORTRAN(writeev,(d,&nev,&fmin,&fmax))”; [writeev.f lines 19–67](https://github.com/Dhondtguido/CalculiX/blob/3bc6885fd6077fe124380c6fd1c38bf9433c4246/src/writeev.f#L19-L67), “writes the eigenvalues in the .dat file”. Real symmetric frequency analysis emits eigenvalue table independent of S/U/RF print requests; negative eigenvalues produce imaginary frequency. Distinguish modal displacement shape from static U.
- ◇ Suggested minimal input deck cards inside the corresponding step [C1,C3]: `*EL PRINT, ELSET=EALL, GLOBAL=YES` followed by `S,E,COORD`; `*NODE PRINT, NSET=NALL, GLOBAL=YES` followed by `U`; `*NODE PRINT, NSET=FIXED, GLOBAL=YES, TOTALS=YES` followed by `RF`. Separate static/frequency decks initially; explicitly select final increment. Preserve existing FRD adapter.

### 4.2 Exact writer-derived text grammar (ASCII real static and symmetric modal subset)

Source snapshot: official CalculiX repository commit `3bc6885fd6077fe124380c6fd1c38bf9433c4246`; not claimed identical across every 2.x release. Code inspected directly. Header whitespace may vary; recognize normalized whitespace but exact column labels and order. The following are normalized literal headers (SET and TIME placeholders), not generated solver output.

**C5 ✓** [printout.f lines 124–140](https://github.com/Dhondtguido/CalculiX/blob/3bc6885fd6077fe124380c6fd1c38bf9433c4246/src/printout.f#L124-L140), [269–277](https://github.com/Dhondtguido/CalculiX/blob/3bc6885fd6077fe124380c6fd1c38bf9433c4246/src/printout.f#L269-L277), [223–226](https://github.com/Dhondtguido/CalculiX/blob/3bc6885fd6077fe124380c6fd1c38bf9433c4246/src/printout.f#L223-L226), [310–315](https://github.com/Dhondtguido/CalculiX/blob/3bc6885fd6077fe124380c6fd1c38bf9433c4246/src/printout.f#L310-L315); quotes are the literal labels in the table. Writer uses E14.7 for header time and blank line before rows.

**C6 ✓** [printoutint.f lines 402–403,431–433,458–459,487–489,630–632](https://github.com/Dhondtguido/CalculiX/blob/3bc6885fd6077fe124380c6fd1c38bf9433c4246/src/printoutint.f#L402-L489), “(i10,1x,i3,1p,6(1x,e13.6))”; [coordinate writer](https://github.com/Dhondtguido/CalculiX/blob/3bc6885fd6077fe124380c6fd1c38bf9433c4246/src/printoutint.f#L630-L632). Global S/E: element ID I10, space, IP I3, then six space+E13.6 fields (Fortran 1P scaling). Local orientations may append a 20-char orientation name. COORD uses three floats.
**C7 ✓** [printoutnode.f lines 37–48,112–129](https://github.com/Dhondtguido/CalculiX/blob/3bc6885fd6077fe124380c6fd1c38bf9433c4246/src/printoutnode.f#L37-L48), [RF writer](https://github.com/Dhondtguido/CalculiX/blob/3bc6885fd6077fe124380c6fd1c38bf9433c4246/src/printoutnode.f#L112-L129): “(i10,1p,3(1x,e13.6))”. U writes mi(2) components with up to six per format; for 3D solid displacement expect three. RF writes three; local nodal transformation may append an A1 marker.

| Block | Header prefix followed by for set SET and time TIME | Row tokens / widths |
|---|---|---|
| S | stresses (elem, integ.pnt.,sxx,syy,szz,sxy,sxz,syz) | element, IP, xx yy zz xy xz yz; I10+1+I3+6×(1+E13.6) |
| E | strains (elem, integ.pnt.,exx,eyy,ezz,exy,exz,eyz) | element, IP, six components in same order |
| COORD | global coordinates (elem, integ.pnt.,x,y,z) | element, IP, x y z |
| U | displacements (vx,vy,vz) | node, ux uy uz; I10+3×(1+E13.6) for solid |
| RF | forces (fx,fy,fz) | node, fx fy fz; same widths as U |
| RF total | total force (fx,fy,fz) | no ID, 6 leading spaces then 3×(1+E13.6) |

✓ [C4] Modal header begins `E I G E N V A L U E   O U T P U T`, followed by MODE NO / EIGENVALUE / FREQUENCY and real/imaginary units. Format I7,4(2X,E14.7); columns: mode, λ, real ω (rad/time), real f (cycles/time), imaginary ω (rad/time). For λ≥0, ω=√λ, f=√λ/(2π), imag=0. For λ<0, real ω=f=0, imag=√(−λ). Synthetic λ=100 s^-2: ω=√100=10 rad/s, f=10/(2π)=1.591549 Hz; λ=−100 gives imaginary 10 rad/s, not a physical 0 Hz PASS.

◇ Parser contract [C4–C7,R5]: streaming finite-state header/rows/termination; record quantity, set, total time, occurrence/step metadata from supplied deck, mode, original ids, output format/version, component names, frame. Support ordinary E/D exponents (existing number parser normalizes D), signs and fixed-width fallback; reject asterisks/overflow, nonfinite, duplicate IDs within block, truncated rows, unexpected component count and unsupported orientation markers. Require explicit selection if multiple blocks match; never silently merge or take last. Preserve raw file digest and row location. Verify completeness against known node/element set and IP count when metadata supplied; don't assume all elements same type. Modal block may contain filtered mode numbers; use explicit mode, distinguish additional participation/effective mass tables. Initial support only real static and real symmetric modes. Actual generated fixtures and version tests are still required.

### 4.3 Comparable reductions

◇ [C1–C7,R5] Recommended tags, proposals only:

| Tag | Exact semantics |
|---|---|
| `ip_vm_max` | max of per-integration-point von Mises over declared region, after same exclusion and time selection |
| `nodal_extrapolated_avg_tensor_vm_max` | von Mises of extrapolated/averaged tensor per node, then max; explicit corner/all-node selection |
| `ip_component_signed_max` / `ip_component_abs_max` | same component, frame, location set; distinguish tensile peak from magnitude |
| `nodal_u_norm_max` / `nodal_u_component_signed_max` | displacement norm or signed component; same node region |
| `nodal_rf_vector_sum` | sum of external nodal force vectors over same support set, not sum of magnitudes |
| `ip_volume_weighted_mean` | integration weights/Jacobian/region mandatory; never equal-row average in its place |
| `probe_ip_nearest` / `probe_nodal_nearest` | physical target, nearest distance, tie rule, component, exclusions |
| `modal_frequency_hz_by_mode` | real positive eigenfrequency, explicit mode ID and matching mode shape when order shifts |

◇ [C5,R5] DAT order xx,yy,zz,xy,xz,yz differs from existing FRD assumption xx,yy,zz,xy,yz,zx. Map named components explicitly, never use FRD indices blindly for DAT probes. For stress tensor s, VM = sqrt(((sxx−syy)^2+(syy−szz)^2+(szz−sxx)^2+6(sxy²+sxz²+syz²))/2). Synthetic pure tension sxx=100 MPa gives sqrt((10000+0+10000)/2)=100 MPa; pure xy=100 gives sqrt(6×10000/2)=173.205 MPa. Opposite uniaxial tensors +100 and −100 MPa each give VM=100, but their averaged tensor is zero, VM=0. Hence average-then-VM and VM-then-average are not interchangeable. Do not infer strain shear convention from stress header; verify tensor/engineering shear and strain measure before E-based comparison.

◇ [R5,C1,C3,C4] Input units must be declared externally, no inference from magnitude or extension. A consistent N/mm system gives stress N/mm²=MPa (1 N/(10^-3 m)^2=10^6 Pa); modal mass unit must be compatible (N·s²/mm = 1000 kg). Compare frames, load sign, load application and constraints, material, geometry/mesh order, step/increment and selection. Stress maxima at point loads, sharp re-entrant edges and ideal constraints can be mesh-sensitive; use matching physical exclusion regions and convergence evidence, never drop peaks merely to pass. COORD output plus geometry mapping can enable an IP region, but it does not recreate nodal extrapolation. Compare separately documented stress probes or smooth analytic benchmarks when reductions differ. Do not claim independence when the reference is the same solver/run/data.

◇ [R1,R2,C1–C7] Comparison record separate from original, storing raw values, units, reduction tags, provenance and tolerance. Proposed scalar tolerance: |x−y|≤atol+rtol|y|, with atol in quantity units and rtol dimensionless; synthetic x=102 MPa, y=100 MPa, atol=0.5 MPa, rtol=0.02 gives |102−100|=2≤0.5+0.02×100=2.5 MPa. If uncertainty interval straddles the threshold, INCONCLUSIVE. Require exact compatibility of tags and metadata; mismatch is INCONCLUSIVE even for equal numbers. Zero reference handled by absolute tolerance. Separate numerical agreement from physical validation.

## 5. Not verified / not reachable

- ◇ MIL-STD-1472H body and current dimensional figure numbers, MIL-HDBK-470A full text, ISO 15534 parts 1–3 full clauses/Annex A and VDI 2246 full guideline not read. Only catalog/abstract statements are verified. No guessed values from these.
- ◇ DOD-HDBK-791 figure screenshot could not be retrieved; numbers are from the extracted original figure text. Historical MIL-STD-1472F Figure 39 image was readable. NASA extracted and rendered documents differed in revision; recorded separately. NASA technical brief and Iowa State lecture screenshots not inspected.
- ◇ Shigley PDF screenshot unavailable; original book text extraction readable. Independent mode-specific axial/torsion f at 1000 cycles, and Dowling original third edition pp. 486–487 not reached. No verified separate fractions asserted. No equality/complex loading policy attributed to author.
- ◇ Three paper full texts not reached; abstract excerpts are marked secondary/unverified. Three repositories' README pages opened; no execution or code audit of their algorithms.
- ◇ No actual ccx execution or .dat fixture validation. Current source writer inspected and manual 2.18 read; version differences, strain convention, complex/cyclic frequency variants, nonlinear time semantics and degenerate/IP count handling need fixtures. No claim of production parser correctness.
- ◇ No repository tests run; report-only. No claim of safety, ergonomic or regulatory conformity.

## 6. Suggested Q1 acceptance criteria (Given / When / Then)

All examples are proposed synthetic fixtures, not normative dimensions, based on the record and sweep contract above [R1–R4,N1].

1. **Clear full path:** Given a positioned tool, hand and obstacles with complete continuous bound ≥ declared clearance and valid target engagement, when service access runs, then PASS with BOUNDED evidence, minimum clearance interval, deterministic id and hashes. [R2,R4]
2. **Blocked approach:** Given the tip fits the opening but the handle intersects a housing rib on approach, when swept, then FAIL for that path and report rib, phase and witness pose. [R4,N1]
3. **Actuation blocked:** Given clear insertion but actual L-key rotation hits a wall, when actuation is checked, then FAIL even if insertion passes; if only a conservative approximation collides, INCONCLUSIVE unless that envelope is itself the requirement. [M3,N1]
4. **Wrong service state:** Given a cover listed as removed but no verified prerequisite removal path, when the item is checked, then no PASS; verify prerequisite or return INCONCLUSIVE. [R1,R4]
5. **Contact exception isolation:** Given intended tip engagement and simultaneous handle/target overlap, when collision is checked, then FAIL forbidden overlap; never exempt whole target. [R4,N1]
6. **Sampling/tolerance:** Given endpoints separated by 1.8 and 2.0 mm, step 0.4 mm, error 0.1 mm, required 1.0 mm, when bounded, then lower=1.8−0.2−0.1=1.5 mm, PASS; if a thin obstacle leaves an unresolved interval at budget expiry, INCONCLUSIVE. [R2,R4]
7. **Alternatives and schema:** Given first declared path blocked and second certified clear, when checking item, then PASS with second witness; all conclusively blocked => FAIL; blocked plus unknown => INCONCLUSIVE. Required malformed/absent geometry cannot become PASS. Validate result against result.schema.json and preserve original records. [R2,R4]
