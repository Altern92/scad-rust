# Roadmap to v2.0 (set 2026-12-09)

Evidence: `docs/research/2026-12-v18-v20-research.md`. Direction and rules: `VISION.md`. Concrete open items:
`NEXT.md`. A version is released only when every acceptance criterion (AC) below has a test that ran green on the
tag commit in Full CI, and every new gate has a negative case that fails without the change.

**v2.0 in one sentence:** given a requirements file and a parametric OpenSCAD model, `scad-check` explores
variants, verifies each against every requirement, and writes an approved design that a third party can re-verify,
without ever approving on INCONCLUSIVE evidence. Measured parts can be compared against the approved model.

**Already in place (v1.x), the base the loop builds on:** `scad_tests.json` requirements that point at validate
checks (limits stay in locked declarations, never in the requirement file); `coverage` from the signed `--all`
receipt (a requirement without a PASS record is UNVERIFIED, exit 2); `approval approve --quote` writing
`requirements.lock` (spec sha256, geometry sha256, checker version, the human's words); `release-gate --profile`,
fail-closed on FAIL, INCONCLUSIVE, UNVERIFIED, evidence below `min_evidence` or a missing approval; `variants --grid`.
What is missing is the link between them: per-variant coverage and gating, a seeded sampler, an artifact that records
the exploration and can be re-verified, and a benchmark.

## v2.0 release criteria

Each must hold on the v2.0 tag commit:

- **R1 (coverage per variant):** `variants` reports the `coverage` verdict of every requirement for every variant;
  a requirement whose `select` matches no record in a variant is UNVERIFIED for that variant (exists for one model
  today; v1.9 extends it to the grid).
- **R2 (no false approval):** a variant is approvable only when `release-gate` would pass for it, or a requirement
  carries an unexpired waiver. Injected solver crashes, missing tools and INCONCLUSIVE results never yield an
  approval (negative tests at the variant level).
- **R3 (reproducible):** `approve --verify approved.json` re-runs from the recorded model hash, parameters, seed and
  tool version and reproduces the same verdicts; a tampered artifact fails.
- **R4 (benchmark):** at least 5 reference designs, each with at least one seeded violating variant; 100 % of the
  seeded violations are rejected; approval rate and median wall time are reported in CI.
- **R5 (metrology):** a synthetic scan with a known transform and a known +0.10 mm defect is registered, the defect is
  found, and the conformance verdict follows the frozen decision rule; the NIST AMMT X4 CT surface vs its CAD runs
  end to end.
- **R6 (trust):** every mutant that can turn a FAIL into a PASS in collisions, motion sweep, fasteners,
  printability and the new v1.8–v2.0 checkers is killed or written down as equivalent with a reason.
- **R7 (speed):** a warm `validate` of `examples/gear_reduction` with unchanged inputs takes at most 40 % of the cold
  run, measured in CI from the result JSON timings (cold today: 12.5 s on the Mac mini).

## v1.8 — speed, trust, wear, scan groundwork

| # | Item | Acceptance criteria (Given / When / Then) |
|---|---|---|
| 1 | **Per-check timings** in the result JSON | Given any validate run, then `timings` lists every gate with wall seconds and render seconds; the sum is within 5 % of the total. |
| 2 | **Verdict cache for expensive mesh checks** (motion sweep, assembly sequence, collisions), keyed by sha256 of every input mesh and declaration plus tool version; render-cache policy for pinned libraries (hash resolved BOSL2 files) | Given an unchanged project, when validate runs twice, then the second run reuses those verdicts and meets R7. Given one edited declaration, a changed mesh, or a changed tool version, then the affected checks recompute (each case a test, built on the H3 cache-attack fixtures). |
| 3 | **H4 false-PASS mutants** finished (collisions: 2 open; fasteners 57 and motion sweep 81 survivors and part of printability not re-run since a session restart) | Given `bench/H4_MUTANTS.md`, then every FAIL→PASS mutant is killed by a test or marked equivalent with a reason; the mutant run is reproducible from a script. |
| 4 | **Wear check, narrow:** PV against a cited limiting PV, Archard depth h = K·p·v·t only inside the tested PV window | Given iglidur G V0 on steel, dry, 20 °C, p·v = 0.6 MPa·m/s, then FAIL with limit 0.5 and the igus source. Given RTP 800 POM on 1018 steel inside 70–350 kPa·m/s, then a depth from the nearest tested K row with the source row cited. Given FDM PLA/PETG, a PV outside the tested window, or an unsourced counterface, then INCONCLUSIVE, never PASS. Records state the K convention (per force or per pressure). |
| 5 | **Scan ingest** (PLY, XYZ, E57 via `ply-rs-bw`, `e57`) | Given a PLY or E57 file, then the point count matches the header and non-finite points are rejected with a count; a corrupted header is exit 4. |
| 6 | **Least-squares fits** (plane, sphere, cylinder, circle, line) | Given the 240 NIST ATS least-squares data sets, then fitted parameters match the reference fits (tolerance set from the data's precision); a corrupted data set fails the test. |

Out of v1.8: ICP, deviation maps, the decision rule (v1.9).

## v1.9 — registration, deviation, requirements

| # | Item | Acceptance criteria |
|---|---|---|
| 7 | **Point-to-plane ICP with diagnostics** (coarse start: declared datums or multi-start) | Given the nominal mesh sampled and moved by a known 5° / 2 mm offset with 0.02 mm noise, then the recovered transform is within 0.01° / 0.005 mm and the record reports RMS, overlap and the covariance condition number. Given a sphere or plain cylinder, then the degenerate direction is flagged and the verdict is INCONCLUSIVE. |
| 8 | **Signed deviation map and statistics** | Given a synthetic scan with a +0.10 mm bump on a 10 mm² patch, then P99 ≥ 0.095 mm, the bump points are flagged, uncovered nominal area is reported, and points beyond the match distance count as unmatched, never as deviation. The viewer colours the map. |
| 9 | **Conformance decision rule** (ISO 14253-1 style guard band from u_c = √(u_scanner² + u_registration² + u_fit²)) | Frozen only after the purchased ISO 14253-1 text is read. Given tolerance ±0.1 and u_c = 0.02, then a value well inside is PASS, one inside the guard band INCONCLUSIVE, one outside FAIL, and the record lists the guard band and every u component. |
| 10 | **Requirement traceability fields** in `scad_tests.json` (schema 2, optional): `parent`, `rationale`, `method` (test/analysis/inspection/demonstration), `status: tbr`; limits stay out of the file | Given a schema-1 file, then it still validates unchanged. Given a requirement with `status: tbr`, then `release-gate` never passes and names it. Given `method: inspection`, then a matching record of a non-inspection check does not satisfy it. |
| 11 | **Per-variant coverage** in `variants` | Given a requirement file and a grid, then each variant's report lists the `coverage` verdict per requirement id and the record ids behind it; a variant is PASS only when `release-gate` (without the human approval step) would pass (R1). |
| 12 | **Seeded sampler** for `variants` (Latin hypercube, `--seed`, `--budget`) and INCONCLUSIVE never approvable | Given the same seed, then the variant set and verdicts are identical across runs. Given an injected solver crash, then that variant is listed with its reason and never ranked as PASS (R2 negative test). |
| 13 | **P65 Feature model type** (holes, faces, datums with stable ids) | Needed by item 11 (a requirement must name a feature) and by GD&T position. Given a model with declared holes, then each hole has a stable id across re-renders with unchanged parameters. |

## v2.0 — the loop closes

| # | Item | Acceptance criteria |
|---|---|---|
| 14 | **Cascade:** cheap checks (geometry, collisions) before expensive ones (FEA, fatigue, motion sweep) | Given a variant rejected by a cheap check, then no expensive check runs for it, and the log shows why. |
| 15 | **Approve a variant:** `approval approve --variant <n>` extends `requirements.lock` with the variant's parameters, the sampler seed and budget, the exploration summary (PASS/REJECTED/PROVISIONAL counts), coverage with margins and waivers (id, reason, approver, expiry); **`approval verify`** re-runs that variant | R2 and R3. |
| 16 | **Loop benchmark** in CI | R4. |
| 17 | **Minimum-zone flatness** | Given synthetic planes with a known peak-to-valley, then the minimum-zone value is at most the least-squares-based value and equals the known value to 1e-6. |
| 18 | **NIST AMMT X4 end to end** | R5 second half. |

## Carried-over items: decisions (2026-12-09)

- **Incremental validation step 2** — kept, reshaped as v1.8 item 2 (measured: warm run = cold run, 12.5 s).
- **P65 Feature model type** — v1.9 item 13; it now has a consumer (requirements and GD&T).
- **H4 mutants** — v1.8 item 3; R2 residual and R2 rest stay optional except where R6 needs them.
- **Captive-pocket calibration on real parts** — stays open; needs real parts, no date.
- **quiddity hole oracle** — stays a bench script until per-callout truth and blind holes are measured.

## Not part of v2.0

These stay under their `VISION.md` conditions: GPU backend (only after a profile shows a CPU check that is slow and
parallel enough; today's hot path is parry3d distance queries, which a cache removes first), published crates, the
viewer as a product, CFD and topology optimisation, P57 drawing parity, P31 creep data.
