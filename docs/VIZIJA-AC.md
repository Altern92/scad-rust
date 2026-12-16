# scad-check v2.0 release criteria R1–R7

Sources: `docs/roadmap-v2.md` (v1.8–v2.0 and the v2.0 release criteria, set 2026-12-09), `VISION.md` (v1.3–v1.7 and
"Later"), `NEXT.md` (ground rules, v1.0.x–v1.2, carried-over items) and `CHANGELOG.md` (what each release shipped).
This file restates every item as Given/When/Then acceptance criteria for the agent-bus Spec & Verification Hub. It
adds no new scope: when this file and a source disagree, the source wins and this file is corrected.

Boxes are ticked only by the verifier from a recorded run, never by hand. A mark after a story title (✅ shipped,
🟡 partly shipped) records what `CHANGELOG.md` or `NEXT.md` says was released; it is not verification. Stories are
numbered R1, R2, ... across the whole file so every AC id (`AC-R<n>.<m>`) is unique.

## R1. Coverage per variant

- [ ] AC-R1.1 Given a requirements file and a variant grid, when `scad-check variants` runs, then each variant's report lists the `coverage` verdict of every requirement id with the record ids behind it.
- [ ] AC-R1.2 Given a requirement whose `select` matches no record in one variant, when `variants` runs, then that requirement is UNVERIFIED for that variant and never PASS.
- [ ] AC-R1.3 Given a variant whose checks all pass but whose `release-gate` (without the human approval step) would fail, when `variants` runs, then the variant is not PASS.

## R2. No false approval

- [ ] AC-R2.1 Given a variant for which `release-gate` would pass, when `approval approve --variant <n>` runs, then `requirements.lock` records that variant's parameters, sampler seed and budget.
- [ ] AC-R2.2 Given a variant with an injected solver crash, when it is approved, then the approval is refused and the variant is listed with its reason and never ranked as PASS.
- [ ] AC-R2.3 Given a variant with an INCONCLUSIVE result or a missing tool, when it is approved, then the approval is refused.
- [ ] AC-R2.4 Given a requirement covered only by a waiver whose expiry date has passed, when the variant is approved, then the approval is refused and the expired waiver is named.

## R3. Reproducible approval

- [ ] AC-R3.1 Given an `approved.json` written by an approval, when `approve --verify approved.json` runs, then it re-runs from the recorded model hash, parameters, seed and tool version and reproduces the same verdicts.
- [ ] AC-R3.2 Given an `approved.json` whose model hash, parameters or verdicts were edited after approval, when it is verified, then verification fails and names the tampered field.

## R4. Loop benchmark

- [ ] AC-R4.1 Given the benchmark set, when it is listed, then it has at least 5 reference designs, each with at least one seeded violating variant.
- [ ] AC-R4.2 Given the benchmark run in CI, when it finishes, then 100 % of the seeded violations are rejected and the approval rate and median wall time are reported.
- [ ] AC-R4.3 Given one seeded violation that the loop does not reject, when the benchmark runs, then the CI job fails.

## R5. Metrology

- [ ] AC-R5.1 Given a synthetic scan of a nominal mesh moved by a known transform with a known +0.10 mm defect, when it is registered and compared, then the recovered transform is within the stated tolerance and the defect is found.
- [ ] AC-R5.2 Given a measured deviation and its combined uncertainty, when conformance is judged, then the verdict follows the frozen decision rule and a value inside the guard band is INCONCLUSIVE, never PASS.
- [ ] AC-R5.3 Given the NIST AMMT X4 CT surface and its CAD model, when the scan pipeline runs, then it completes end to end and writes a deviation record.

## R6. Trust: no surviving false-PASS mutants

- [ ] AC-R6.1 Given the mutant runs for collisions, motion sweep, fasteners, printability and every v1.8–v2.0 checker (wear, requirements, feature discovery, variants, and the metrology scan, fit, ICP, deviation, conformance and flatness modules), when the results are read, then every FAIL→PASS mutant is killed by a test or written down as equivalent with a reason (reworded 2026-12-15: the v1.8–v2.0 checkers are named; the R8 timings and R9 verdict cache are not checkers).
- [ ] AC-R6.2 Given the mutant run script, when it is re-run on the same commit, then it reproduces the recorded survivor list.

## R7. Speed

- [ ] AC-R7.1 Given `examples/gear_reduction` with unchanged inputs, when `validate` runs warm after a cold run, then the warm wall time from the result JSON timings is at most 40 % of the cold run, measured in CI.
- [ ] AC-R7.2 Given one changed declaration, mesh or tool version, when `validate` runs again, then the affected checks recompute instead of reusing cached verdicts.

# v1.8 speed, trust, wear, scan groundwork R8–R13

Source: `docs/roadmap-v2.md`, v1.8 items 1–6. Out of v1.8: ICP, deviation maps, the decision rule.

## R8. Per-check timings in the result JSON (✅ unreleased 1.8, #215)

- [ ] AC-R8.1 Given any `validate` run, when the result JSON is read, then `timings` lists every gate with wall seconds and render seconds.
- [ ] AC-R8.2 Given the same run, when the gate wall seconds are summed, then the sum is within 5 % of the total wall time.
- [ ] AC-R8.3 Given two runs that differ only in timing, when their records, verdicts, part render and verdict cache keys and signed receipt contents are compared, then they are identical; only the receipt's signing time `when` and the HMAC that covers it differ (reworded 2026-12-15: a signature over a timestamp cannot repeat).

## R9. Verdict cache for expensive mesh checks

- [ ] AC-R9.1 Given an unchanged project, when `validate` runs twice, then the second run reuses the motion sweep, assembly sequence and collision verdicts and meets R7.
- [ ] AC-R9.2 Given one edited declaration, when `validate` runs again, then every check that reads it recomputes (test built on the H3 cache-attack fixtures).
- [ ] AC-R9.3 Given a changed input mesh or a changed tool version, when `validate` runs again, then the affected checks recompute and no cached PASS is reused.
- [ ] AC-R9.4 Given a project that includes a pinned library (BOSL2), when the resolved library files change, then the render cache key changes.

## R10. H4 false-PASS mutants finished (🟡 motion_sweep and fasteners done, #217, #218)

- [ ] AC-R10.1 Given `bench/H4_MUTANTS.md`, when it is read, then every FAIL→PASS mutant in collisions, motion sweep, fasteners and printability is killed by a named test or marked equivalent with a reason.
- [ ] AC-R10.2 Given `bench/h4_mutants.sh` on the same commit, when it is re-run, then it reproduces the recorded killed and survivor lists.

## R11. Narrow wear check (✅ unreleased 1.8, #216)

- [ ] AC-R11.1 Given iglidur G V0 on steel, dry, 20 °C, p·v = 0.6 MPa·m/s, when `check-wear` runs, then the verdict is FAIL with limit 0.5 and the igus source cited.
- [ ] AC-R11.2 Given RTP 800 POM on 1018 steel inside 70–350 kPa·m/s, when `check-wear` runs, then it reports an Archard depth from the tested K rows that bracket the PV value, using the higher (conservative) K, and cites those rows (reworded 2026-12-15: the conservative bracket replaces the nearest row).
- [ ] AC-R11.3 Given FDM PLA or PETG, a PV outside the tested window, or an unsourced counterface, when `check-wear` runs, then the verdict is INCONCLUSIVE, never PASS.
- [ ] AC-R11.4 Given any wear record, when it is read, then it states the K convention (per force or per pressure) and the sha256 of the material table.

## R12. Scan ingest (PLY, XYZ, E57)

- [ ] AC-R12.1 Given a PLY or E57 file, when it is ingested, then the point count matches the header.
- [ ] AC-R12.2 Given a file with non-finite points, when it is ingested, then those points are rejected and their count is reported.
- [ ] AC-R12.3 Given a file with a corrupted header, when it is ingested, then the command exits 4.

## R13. Least-squares fits (plane, sphere, cylinder, circle, line)

- [ ] AC-R13.1 Given the 240 NIST ATS least-squares data sets, when each is fitted, then the parameters match the reference fits within a tolerance set from the data's precision.
- [ ] AC-R13.2 Given a corrupted NIST data set, when the test runs, then it fails.
- [ ] AC-R13.3 Given a degenerate input (collinear points for a plane, too few points), when a fit runs, then it returns an error and no fitted value.

# v1.9 registration, deviation, requirements R14–R20

Source: `docs/roadmap-v2.md`, v1.9 items 7–13.

## R14. Point-to-plane ICP with diagnostics

- [ ] AC-R14.1 Given the nominal mesh sampled and moved by a known 5° / 2 mm offset with 0.02 mm noise, when ICP runs, then the recovered transform is within 0.01° / 0.005 mm.
- [ ] AC-R14.2 Given any ICP run, when its record is read, then it reports RMS, overlap and the covariance condition number.
- [ ] AC-R14.3 Given a sphere or a plain cylinder, when ICP runs, then the degenerate direction is flagged and the verdict is INCONCLUSIVE.

## R15. Signed deviation map and statistics

- [ ] AC-R15.1 Given a synthetic scan with a +0.10 mm bump on a 10 mm² patch, when the deviation map is computed, then P99 ≥ 0.095 mm and the bump points are flagged.
- [ ] AC-R15.2 Given a scan that misses part of the nominal surface, when the map is computed, then the uncovered nominal area is reported.
- [ ] AC-R15.3 Given points beyond the match distance, when the map is computed, then they count as unmatched and never as deviation.
- [ ] AC-R15.4 Given a deviation record, when its PLY sidecar is read, then the vertex colours encode the signed deviation (red positive, blue negative, white unmatched) on a symmetric scale (reworded 2026-12-15: any PLY viewer shows these colours; there is no viewer of our own to test).

## R16. Conformance decision rule (ISO 14253-1 style guard band)

- [ ] AC-R16.1 Given tolerance ±0.1 and u_c = 0.02, when a value well inside the zone is judged, then the verdict is PASS.
- [ ] AC-R16.2 Given the same tolerance and u_c, when a value inside the guard band is judged, then the verdict is INCONCLUSIVE.
- [ ] AC-R16.3 Given the same tolerance and u_c, when a value outside the zone is judged, then the verdict is FAIL.
- [ ] AC-R16.4 Given any conformance record, when it is read, then it lists the guard band and every u component (scanner, registration, fit).
- [ ] AC-R16.5 Given a conformance record, when it is written, then it carries `iso_clause_text_verified: false` until the owner confirms the purchased ISO 14253-1 text was read (reworded 2026-12-12: the rule stays provisional, not frozen).

## R17. Requirement traceability fields (schema 2)

- [ ] AC-R17.1 Given a schema-1 `scad_tests.json`, when it is validated, then it still validates unchanged.
- [ ] AC-R17.2 Given a requirement with `status: tbr`, when `release-gate` runs, then it never passes and names that requirement.
- [ ] AC-R17.3 Given a requirement with `method: inspection`, when only a non-inspection check record matches it, then the requirement is not satisfied.
- [ ] AC-R17.4 Given a schema-2 file that contains a numeric limit, when it is validated, then it is rejected (limits stay in locked declarations).

## R18. Per-variant coverage in `variants`

- [ ] AC-R18.1 Given a requirement file and a grid, when `variants` runs, then each variant's report lists the coverage verdict per requirement id and the record ids behind it.
- [ ] AC-R18.2 Given a variant that `release-gate` (without the human approval step) would block, when `variants` runs, then the variant is not PASS.

## R19. Seeded sampler for `variants`

- [ ] AC-R19.1 Given the same `--seed` and `--budget`, when `variants` runs twice with Latin hypercube sampling, then the variant set and verdicts are identical.
- [ ] AC-R19.2 Given an injected solver crash in one variant, when `variants` runs, then that variant is listed with its reason and never ranked as PASS.
- [ ] AC-R19.3 Given a variant with an INCONCLUSIVE result, when variants are ranked, then it is never offered as approvable.

## R20. P65 Feature model type

- [ ] AC-R20.1 Given a model with declared holes, when it is re-rendered with unchanged parameters, then each hole keeps the same stable id.
- [ ] AC-R20.2 Given a requirement that names a feature id, when `coverage` runs, then it selects records of that feature only.
- [ ] AC-R20.3 Given a requirement that names a feature id the model does not have, when the requirements file is loaded, then it is a usage error (exit 4) naming the id; a feature that existed at approval and has since vanished makes the requirement UNVERIFIED (reworded 2026-12-12).

# v2.0 the loop closes R21–R25

Source: `docs/roadmap-v2.md`, v2.0 items 14–18. Items 15, 16 and 18 are accepted by R2–R5 above; the ACs here add only
what those criteria do not state.

## R21. Cheap-before-expensive cascade

- [ ] AC-R21.1 Given a variant rejected by a cheap check (geometry, collisions), when the cascade runs, then no expensive check (FEA, fatigue, motion sweep) runs for it.
- [ ] AC-R21.2 Given such a variant, when the log is read, then it names the cheap check that rejected it.
- [ ] AC-R21.3 Given a variant whose cheap checks pass, when the cascade runs, then every expensive check runs and none is skipped.

## R22. Approve a variant and verify the approval

- [ ] AC-R22.1 Given an approved variant, when `requirements.lock` is read, then it holds the exploration summary (PASS / REJECTED / PROVISIONAL counts), coverage with margins, and each waiver with id, reason, approver and expiry.
- [ ] AC-R22.2 Given an approved variant, when `approval verify` runs, then it re-runs that variant and reports the same verdicts (R3).
- [ ] AC-R22.3 Given a variant that R2 forbids approving, when `approval approve --variant <n>` runs, then nothing is written to `requirements.lock`.

## R23. Loop benchmark in CI

- [ ] AC-R23.1 Given the CI workflow, when it is read, then a job runs the loop benchmark of R4 and fails on any accepted seeded violation.
- [ ] AC-R23.2 Given a benchmark run, when its output is read, then approval rate and median wall time are recorded.

## R24. Minimum-zone flatness

- [ ] AC-R24.1 Given synthetic planes with a known peak-to-valley, when minimum-zone flatness is computed, then it equals the known value to 1e-6.
- [ ] AC-R24.2 Given the same point sets, when least-squares-based flatness is computed, then the minimum-zone value is at most that value.
- [ ] AC-R24.3 Given points with no unique least-squares plane normal, when flatness is computed, then it still returns a value from a fallback frame and does not error.

## R25. NIST AMMT X4 end to end

- [ ] AC-R25.1 Given the NIST AMMT X4 CT surface and its CAD model, when the scan pipeline runs (ingest, register, deviation, conformance), then every stage writes a record and the run ends with a deviation record.
- [ ] AC-R25.2 Given the X4 data are missing, when the pipeline test runs with `SCAD_TEST_REQUIRE_TOOLS=1`, then it fails instead of skipping.

# Cross-cutting rules R26–R32

Source: `NEXT.md` §0 ground rules and "Not in scope", `VISION.md` "Rules for every item below". These apply to every
other story.

## R26. Not checked is never PASS

- [ ] AC-R26.1 Given a requirement with no executed check, when `coverage` or `release-gate` runs, then it is reported UNVERIFIED and the overall result is not PASS.
- [ ] AC-R26.2 Given a measurement whose uncertainty interval straddles its limit, when the check runs, then the verdict is INCONCLUSIVE, not PASS.
- [ ] AC-R26.3 Given a discovered candidate (feature, defect, missing check), when it is reported, then it stays a candidate until a human or a declaration confirms it and never becomes a PASS on its own.

## R27. Exit-code contract

- [ ] AC-R27.1 Given any command, when it finishes, then its exit code follows the command's exit map in `scad-modeler/schema/cli-surface.json` (0 PASS, 2 not checked, 3 FAIL, 4 usage, 5 inconclusive, 1 crash only, with recorded legacy exceptions).
- [ ] AC-R27.2 Given an exit map that changes without a matching `cli-surface.json` update, when the stable-CLI test runs, then it fails.

## R28. Discretised methods report resolution

- [ ] AC-R28.1 Given an SDF, voxel, sampling or Monte Carlo check, when its record is read, then it carries its resolution, as an uncertainty on the measured value or, when the value is not a length, as a separate resolution field with its unit (reworded 2026-12-15: a voxel volume carries a volume interval and a separate location resolution in mm).
- [ ] AC-R28.2 Given such a check whose value lies within its resolution of the limit, when it runs, then the verdict is INCONCLUSIVE.

## R29. Data needs a source

- [ ] AC-R29.1 Given a material, friction, wear, deviation or fatigue value used by a verdict, when the record is read, then it cites a source and an uncertainty.
- [ ] AC-R29.2 Given such a value with no source, when the check runs, then it gives no PASS verdict (UNVERIFIED or INCONCLUSIVE); a FAIL may stand, because an untraced value can reject a design but never accept it (reworded 2026-12-16, owner delegated; check-fea also withholds FAIL).
- [ ] AC-R29.3 Given a declaration written by an AI (`joints.json`, `limits.lock`, load cases, materials), when it is the only support for a verdict, then the record does not count it as independent evidence.

## R30. Independent evidence (common-cause rule)

- [ ] AC-R30.1 Given a reference value in a test or benchmark, when its provenance is read, then `docs/spec/reference-provenance.md` names its source (human-approved requirement, analytic formula, independent solver, external model, datasheet or measurement), and a value without such a source is marked UNSOURCED (reworded 2026-12-15: whether a source is independent of the model's author is judged by a human, not by a test).
- [ ] AC-R30.2 Given two results that share a geometry hash, solver, material source or requirement source, when independence is judged, then they do not count as independent evidence.
- [ ] AC-R30.3 Given the planted-defect benchmark, when a release is prepared, then a hidden part of it, kept outside the repository, is run.

## R31. Rust and POSIX only, verified on every merge

- [ ] AC-R31.1 Given the repository, when `git ls-files '*.py'` runs, then it prints nothing.
- [ ] AC-R31.2 Given a merge to `main`, when CI runs, then `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --release` and `scad-modeler/tests/run_all.sh` pass on Linux; the same checks run on macOS in the scheduled full CI and on every release tag, and a release is not drafted unless they pass (reworded 2026-12-16 to match docs/ci-policy.md: heavy checks are scheduled, not per merge; owner delegated).
- [ ] AC-R31.3 Given a new fix, when its PR is reviewed, then it has a test that fails on the old code and a negative case or mutant the test kills.

## R32. GPU is a conservative pre-filter only

- [ ] AC-R32.1 Given any GPU code path, when it skips work, then a proven bound shows no possible collision was dropped.
- [ ] AC-R32.2 Given any final PASS or FAIL, when its record is read, then it was computed on the CPU in f64.
- [ ] AC-R32.3 Given a proposal to start GPU work, when it is reviewed, then it carries a profile of a real model showing a slow, parallel, memory-fitting CPU check and a measured speedup including transfer cost.

# v1.0.x make the existing verdicts hard to fool R33–R43

Source: `NEXT.md` §1–3. Gate to leave v1.0.x: the hardening items are closed and the planted-defect benchmark catches
every planted defect with no false alarm on the clean controls.

## R33. v1.0.0 release defects (✅ v1.0.0)

- [ ] AC-R33.1 Given a small body fully inside a big one, when `collisions` or a motion sweep runs, then it FAILs as a collision (fixture `containment_full`).
- [ ] AC-R33.2 Given a seat with an obstruction or a rotated slab, when seat inference runs, then the inferred width does not shrink into a PASS and the slab is not read as a feature (P78).
- [ ] AC-R33.3 Given a cavity vented only by a hole under 3.5 mm, when `check-printability` runs, then it WARNs for fdm and FAILs for sla and sls (fixture `printability_small_vent`).
- [ ] AC-R33.4 Given an OCCT import that exceeds `SCAD_OCCT_TIMEOUT_S` or crashes, when `import-step` runs, then the child process is stopped and the exit code is 5.

## R34. A/B instrument (✅ v1.0.x, PR #8)

- [ ] AC-R34.1 Given two binaries and a project, when `bench/ab_compare.sh` runs, then it exits 0 when normalised `CHECK_RESULT` lines and exit codes match and 3 when they differ.
- [ ] AC-R34.2 Given a project that cannot run, when `ab_compare.sh` runs, then it exits 2; given bad arguments, it exits 4.

## R35. H1 validated numbers at the input boundary (✅ v1.0.x, PR #15)

- [ ] AC-R35.1 Given every JSON and CLI reader, when it is fed `NaN`, `inf`, a wrong JSON type or an out-of-range value, then the command exits 4.
- [ ] AC-R35.2 Given a valid negative signed offset, when it is read, then it is accepted.
- [ ] AC-R35.3 Given the source tree, when it is searched, then no raw `as_f64()` on user input exists outside `scad_core::num`.

## R36. H2 property and fuzz tests (✅ v1.0.x, PR #21)

- [ ] AC-R36.1 Given proptest inputs to the STL reader, `limits.lock`, `joints.json` and motion paths, when the tests run, then there is no panic, no exit 1 and no PASS on non-finite input.

## R37. H3 cache and dependency attacks (✅ v1.0.x, PR #23)

- [ ] AC-R37.1 Given an edited `use<>` chain, a swapped library under the same path, a changed `-D` value or a changed OpenSCAD binary, when `validate` runs from a warm cache, then it is a cache miss and no stale PASS is reused.
- [ ] AC-R37.2 Given clock skew or a truncated cache entry, when `validate` runs, then the result is a cache miss or exit 2/5, never a reused PASS.

## R38. H4 false-PASS mutants are mandatory (🟡 see R10)

- [ ] AC-R38.1 Given the R2 survivors that can turn a FAIL into a PASS (verdict comparisons, limits, early returns in collisions, motion sweep, fasteners, printability drain, check-limits), when `bench/H4_MUTANTS.md` is read, then each is killed by a test or written down as equivalent with a reason.

## R39. H5 metamorphic tests (✅ v1.0.x, PR #27)

- [ ] AC-R39.1 Given a real fixture, when the whole assembly is moved or rotated, or bodies A and B are swapped, then the collision verdict and pair distances do not change within the stated tolerance.
- [ ] AC-R39.2 Given a mesh scaled by k, when its volume is measured, then it scales by k³; given reordered triangles, volume and topology do not change.
- [ ] AC-R39.3 Given linear FEA, when the load is doubled or reversed, then the deflection doubles or flips sign.
- [ ] AC-R39.4 Given a mutant that breaks one relation, when `tests/metamorphic.rs` runs, then it fails.

## R40. H6 licence audit (✅ v1.0.x, PR #19)

- [ ] AC-R40.1 Given CI, when `cargo deny check` runs, then licences, advisories and sources pass.
- [ ] AC-R40.2 Given `docs/licences.md`, when it is read, then it lists every C/C++ library and external program shipped per feature set with its licence.

## R41. Planted-defect benchmark grows (✅ v1.0.x, PR #27)

- [ ] AC-R41.1 Given every confirmed false PASS (adversarial review, user incident), when `bench/` is listed, then each is a planted defect.
- [ ] AC-R41.2 Given the benchmark, when it runs, then every planted defect is caught and no clean control raises a false alarm.

## R42. Captive-pocket calibration on real parts

- [ ] AC-R42.1 Given real printed parts with a closed T-slot or captive pocket behind a neck narrower than 3.5 mm, when `check-printability` runs, then its verdict matches whether the real part drained, recorded per part.
- [ ] AC-R42.2 Given a pocket that drained on the real part, when the check flags it, then the calibration record lists it as a false alarm.

## R43. R2 residual and rest (optional)

- [ ] AC-R43.1 Given the sampled R2 survivors, when they are re-run, then each is killed or written down as practically equivalent with a reason.
- [ ] AC-R43.2 Given the remaining checkers, when `cargo mutants` runs on them, then the survivor list is recorded in `bench/`.

# v1.1 one verification core R44–R54

Source: `NEXT.md` §4. Gate: every checker reads parts from the registry, every result lands in a Validation Record v2,
and the coverage matrix shows unverified requirements as unverified.

## R44. P65 engineering model (body registry) (✅ v1.1.0)

- [ ] AC-R44.1 Given a project, when `validate` runs, then it builds the engineering model once and every checker resolves names through it.
- [ ] AC-R44.2 Given two parts with the same bounding box but different geometry, when `same_geometry` runs, then the symmetric-difference volume tells them apart.
- [ ] AC-R44.3 Given a declaration that names a missing part, when the model is built, then the dangling declaration is reported.
- [ ] AC-R44.4 Given names that differ only in case on a case-sensitive file system, when the model is built, then they are told apart (D12).

## R45. Reference projects (✅ v1.1.0, grows every version)

- [ ] AC-R45.1 Given `bench/reference/`, when it is listed, then each project has a correct version, broken variants, independently computed reference values and the expected verdict per check.
- [ ] AC-R45.2 Given `bench/reference/run.sh` in ci-full, when a broken variant passes, then the job fails.

## R46. Units and frames in types (✅ v1.1.0)

- [ ] AC-R46.1 Given the model boundary, when lengths, angles, forces and stresses are read, then they are newtypes (`Length`, `Angle`, `Force`, `Stress`).
- [ ] AC-R46.2 Given a part-local point and a world point, when code compares them without a transform, then it does not compile.

## R47. Project tests (`scad-check test`) (✅ v1.1.0)

- [ ] AC-R47.1 Given a `scad_tests.json` requirement for min clearance, coaxial, motion range or parameter-effect direction, when `scad-check test` runs, then it composes the existing checks and reports a verdict per requirement id.
- [ ] AC-R47.2 Given a test file that tries to run a shell command, write a file or change a locked limit, when it is validated, then it is rejected.

## R48. Formula registry (✅ v1.1.0)

- [ ] AC-R48.1 Given a checker that uses a formula without a registry entry, when CI runs, then it fails.
- [ ] AC-R48.2 Given a registry entry without a passing reference test or negative test, when CI runs, then it fails.
- [ ] AC-R48.3 Given any entry, when it is read, then it has equation, source with edition and clause, assumptions, validity domain, units and `source_status`.

## R49. P64 measurement uncertainty (✅ v1.1.0)

- [ ] AC-R49.1 Given a measured value, when its record is read, then it carries an interval marked proven bound or empirical estimate.
- [ ] AC-R49.2 Given an interval that straddles its limit, when the check runs, then it is INCONCLUSIVE and names what would resolve it (`$fn`, pitch or step).
- [ ] AC-R49.3 Given an empirical estimate close to a limit, when the check runs, then it does not give PASS.

## R50. P66 Validation Record v2 (✅ v1.1.0)

- [ ] AC-R50.1 Given any result, when its record is read, then it has checker version, input geometry hash, OpenSCAD version, `libs.lock` hash, environment, value with uncertainty, limit, verdict and evidence class.
- [ ] AC-R50.2 Given a record with a missing hash, when it is written, then that is an error.
- [ ] AC-R50.3 Given geometry repaired on import, when a PASS depends on it, then the PASS is INCONCLUSIVE unless the profile allows that repair class with a measured maximum deviation.

## R51. Requirement coverage matrix (✅ v1.1.0, PR #35)

- [ ] AC-R51.1 Given a signed `--all` receipt, when `scad-check coverage` runs, then each requirement maps to the checks that ran on it and their verdicts.
- [ ] AC-R51.2 Given one requirement with no PASS record, when `coverage` runs, then it is UNVERIFIED and the command exits 2.

## R52. P76 approval status (✅ v1.1.0, PR #35)

- [ ] AC-R52.1 Given an approved project, when the spec, geometry hash or checker version changes, then `approval status` shows the approval as void.
- [ ] AC-R52.2 Given `approval approve --quote`, when it runs, then `requirements.lock` records the human's words.

## R53. Release gate (✅ v1.1.0, PR #35)

- [ ] AC-R53.1 Given any FAIL, INCONCLUSIVE, UNVERIFIED, evidence below `min_evidence` or a missing approval, when `release-gate --profile <name>` runs, then it blocks.
- [ ] AC-R53.2 Given everything closed, when it runs, then only it prints `RELEASE_STATUS: COMPLETE`; an agent can only report `PROPOSED_COMPLETE`.

## R54. Small checker fixes P79, P82, P83 (✅ v1.1.0, PR #24)

- [ ] AC-R54.1 Given a 12-tooth bevel with z/cosγ < 2/sin²α, when the gear check runs, then it WARNs about undercut.
- [ ] AC-R54.2 Given every example, when `validate` runs, then it passes the joint-overlap rule with derived `max_overlap_mm3` values.
- [ ] AC-R54.3 Given any FAIL hint, when it is read, then it names the part, measured vs required value, and how to fix it.

# v1.2 AI agents and CI R55–R65

Source: `NEXT.md` §5–6.

## R55. Result schema (✅ v1.2.0, PR #83)

- [ ] AC-R55.1 Given any command with `--result-json`, when it runs, then the output validates against `scad-modeler/schema/result.schema.json`.
- [ ] AC-R55.2 Given a minor schema version, when it is compared with the previous one, then it only adds optional fields (compatibility test).

## R56. MCP interface (✅ v1.2.0)

- [ ] AC-R56.1 Given `scad-check mcp`, when a client calls validate, measure, check_rules, emit_part or coverage, then it returns the result schema.
- [ ] AC-R56.2 Given a call with undeclared arguments, or one that tries to approve, sign or change limits, when it reaches the server, then the server refuses it.
- [ ] AC-R56.3 Given input text (part names, comments, PMI, file contents), when it is returned, then it appears only in fields marked untrusted.

## R57. Parametric diagnostics (✅ v1.2.0, PR #86)

- [ ] AC-R57.1 Given a failing fit, when its record is read, then it names the controlling parameter, its allowed range and the dependent parts.
- [ ] AC-R57.2 Given the gain, when it is measured, then it comes from two re-renders of that parameter made the same way.

## R58. Sandboxed validator (✅ v1.2.0, PR #87, #91)

- [ ] AC-R58.1 Given the validator image, when it runs, then it has no network, no compilers, a non-root user and a read-only project.
- [ ] AC-R58.2 Given a receipt it signed, when it is verified, then it verifies; given a tampered receipt, verification fails.
- [ ] AC-R58.3 Given inputs over the complexity budget, when `validate` runs, then it stops before rendering with the limit named and does not time out.

## R59. Incremental validation step 1 and geometric diff (✅ v1.2.0, PR #84)

- [ ] AC-R59.1 Given two versions, when `scad-check diff A B` runs, then it reports added and removed material, changed holes, mass, inertia and part positions.
- [ ] AC-R59.2 Given a change, when `--since --plan` runs, then the rerun plan covers every check a full run would change (soundness test against full runs).

## R60. Stable CLI and API (✅ v1.2.0, PR #85)

- [ ] AC-R60.1 Given a breaking or unrecorded additive change to commands, flags or exit maps, when the `cli-surface.json` test runs, then it fails.

## R61. External benchmark subset (🟡 v1.2.0, PR #40; STEP false FAILs open)

- [ ] AC-R61.1 Given `bench/external/`, when it is listed, then each case has its source, licence and an independently known expected result.
- [ ] AC-R61.2 Given Thingi10K broken meshes, when they are checked, then there is no panic and no false PASS.
- [ ] AC-R61.3 Given the 4 valid STEP files that `import-step` falsely FAILed, when they are imported, then they pass.

## R62. CI time (✅ v1.2.0, PR #38)

- [ ] AC-R62.1 Given ci-fast, when it runs on pull requests, then the median wall time of the last 20 successful runs is at most 15 minutes, it uses nextest, and the slow drain tests run only nightly and in ci-full. (Owner decision 2026-12-15: the earlier 2-minute target is not reachable with the Manifold build; measured median 11-12 min.)
- [ ] AC-R62.2 Given the build, when it is profiled, then the share of compile time spent on Manifold is recorded.

## R63. Pure-Rust Manifold spike (✅ decided, PR #82)

- [ ] AC-R63.1 Given the `manifold-rust` backend, when its `NotClosed` or `Cancelled` error occurs, then it maps to FAIL or INCONCLUSIVE, never PASS.
- [ ] AC-R63.2 Given the spike result, when it is read, then it records build time for both backends and the decision not to switch.

## R64. P68 short path for one part (✅ v1.2.0, PR #37, #49)

- [ ] AC-R64.1 Given the short `SKILL.md` router, when `skill_commands.rs` runs, then every command it names exists in `scad-check --help`.

## R65. Windows support (✅ v1.6.0)

- [ ] AC-R65.1 Given Full CI, when a tag is built, then the `windows` job (Clippy, tests, zip install smoke test) must be green.
- [ ] AC-R65.2 Given `install.ps1` without `-Replace` on an existing install, when it runs, then it refuses.
- [ ] AC-R65.3 Given a record on Windows, when its geometry path is read, then it is `/`-separated.

# v1.3 mechanisms and undeclared defects R66–R77

Source: `VISION.md` v1.3; shipped items per `CHANGELOG.md` 1.3.0.

## R66. Continuous collision detection (✅ v1.3.0)

- [ ] AC-R66.1 Given the CCD-0 benchmark, when sampled `motion-sweep` and CCD both run, then CCD finds every collision the samples miss.
- [ ] AC-R66.2 Given linear motion, rotation about a fixed axis, coupled pairs and composed drivers (CCD-1 to CCD-4), when an interval's bound d0 − Vmax·Δt stays above the required gap, then that interval is safe.
- [ ] AC-R66.3 Given an interval whose bound cannot stay above the gap, when it cannot be split further, then the verdict is INCONCLUSIVE, never PASS.

## R67. Kinematic graph (✅ v1.3.0, #101)

- [ ] AC-R67.1 Given declared joints with degrees of freedom, when the graph is built, then Grübler mobility is reported per grounded assembly.
- [ ] AC-R67.2 Given an under- or over-constrained assembly, when the graph is checked, then it is flagged.

## R68. Assembly path and tool access (✅ v1.3.0)

- [ ] AC-R68.1 Given each part, when the insertion check runs, then it reaches its place along a straight path without collision or the blocking part is named.
- [ ] AC-R68.2 Given a declared fastener, when tool access runs, then a hex key or screwdriver envelope sized by the ISO 4762 key reaches it or the check FAILs.

## R69. Swallowed declared contacts in motion sweep

- [ ] AC-R69.1 Given a declared contact in which one part swallows more than 25 % of the other, when `motion-sweep` runs, then it FAILs as `collisions` already does.
- [ ] AC-R69.2 Given a declared contact below the 25 % rule, when `motion-sweep` runs, then the verdict is unchanged.

## R70. Feature discovery (🟡 v1.3.0: holes, shafts, seats, pockets; threads and gears open)

- [ ] AC-R70.1 Given a part with undeclared holes, shafts, bearing seats, counterbores or pockets, when `discover-features` runs, then each is listed as a candidate with measured values and a confidence, never a verdict.
- [ ] AC-R70.2 Given a part with threads or gears, when `discover-features` runs, then they are listed as candidates.
- [ ] AC-R70.3 Given a round bore floor, when discovery runs, then it is not reported as a pocket.

## R71. `scad-check audit` (✅ v1.3.0, #111)

- [ ] AC-R71.1 Given discovered candidates and declarations, when `audit` runs, then candidates with no declaration (for example bolt holes without a `fasteners.json` entry) are listed as unverified.
- [ ] AC-R71.2 Given a moving assembly without end positions or a motor mount without a load case, when `audit` runs, then the missing check is listed as unverified.

## R72. SDF and voxel whole-part audit (🟡 v1.3.0: gaps and cavities)

- [ ] AC-R72.1 Given a part with a narrow gap or an enclosed cavity, when the voxel audit runs, then it is found, the record reports the location resolution as sqrt(3) x voxel pitch, and the pitch is not claimed as a bound on volume error. (Owner decision 2026-12-15: the code is right; pitch does not bound volume error.)
- [ ] AC-R72.2 Given a part with a thin wall, a blocked channel or an unreachable face, when the audit runs, then it is found with ray-cast wall thickness per facet.
- [ ] AC-R72.3 Given an open or non-manifold mesh, when inside/outside uses generalized winding numbers, then the mesh still does not pass the topology check.

## R73. Robust geometry where it decides a verdict (✅ v1.3.0, #103)

- [ ] AC-R73.1 Given a point exactly on a surface, when containment is classified, then it is OnBoundary from exact `orient3d` / `orient2d`, not the side the f64 winding sum gave.
- [ ] AC-R73.2 Given exact mesh boolean references, when `mesh_boolean` tests run, then results match them.

## R74. Assembly blocking matrix (✅ v1.3.0, #96)

- [ ] AC-R74.1 Given an assembly, when the blocking matrix is built, then it records which part blocks which along ±x/±y/±z and declared directions from collision sweeps.

## R75. Automatic repair (`scad-check repair`) (✅ v1.3.0, #121, #124)

- [ ] AC-R75.1 Given a failing fit, when `repair` runs, then it proposes a parameter change, re-renders and accepts it only if the FAIL is gone and no other check got worse.
- [ ] AC-R75.2 Given a fix that would touch a protected parameter or a locked limit, when `repair` runs, then it refuses.
- [ ] AC-R75.3 Given the reference projects, when the repair gate is measured, then at least 80 % of seeded FAILs are fixed in at most 2 tries with zero new regressions.

## R76. Component library (🟡 v1.3.0: bearings and fasteners; motors open)

- [ ] AC-R76.1 Given a bearing seat, when it is checked, then it names matching bearings from a sourced table.
- [ ] AC-R76.2 Given a fastener size missing from the chosen table, when it is looked up, then the other table and then 1.8·d are used, each with a warning.
- [ ] AC-R76.3 Given a motor, when it is looked up, then it comes from a table with source and reliability tag.

## R77. quiddity as hole oracle: next measurements

- [ ] AC-R77.1 Given blind holes, fillets, chamfers and patterns, when the quiddity bench script runs, then false positive and false negative counts are recorded.
- [ ] AC-R77.2 Given NIST models, when per-callout hole size and position truth exists, then quiddity is scored against it.
- [ ] AC-R77.3 Given those measurements are missing, when quiddity is proposed for a check, then it stays a bench script.

# v1.4 physics with evidence R78–R85

Source: `VISION.md` v1.4; shipped items per `CHANGELOG.md` 1.3.0 and 1.4.0.

## R78. Materials database (✅ v1.4.0, #140)

- [ ] AC-R78.1 Given a material value, when it is read, then it has a cited source, an uncertainty and an evidence class.
- [ ] AC-R78.2 Given orthotropic values whose stiffness matrix is not positive definite, when they are loaded, then they are rejected.

## R79. Scenarios and load cases (✅ v1.4.0, #132)

- [ ] AC-R79.1 Given declared scenarios, when checks run, then each scenario is covered by load cases or reported UNVERIFIED.
- [ ] AC-R79.2 Given several scenarios, when results are summarised, then the worst case per scenario is reported.

## R80. FEA verification (✅ v1.4.0)

- [ ] AC-R80.1 Given analytic benchmarks (cantilever, modal, thick cylinder, plate with a hole, NAFEMS LE1), when CI runs, then each matches within its tolerance.
- [ ] AC-R80.2 Given a FEA result without a mesh-convergence series, when it is judged, then it is INCONCLUSIVE.
- [ ] AC-R80.3 Given a FEA record, when it is read, then verification, convergence and validation are reported apart.

## R81. External solver adapters (CalculiX) (✅ v1.4.0, #146)

- [ ] AC-R81.1 Given `solver: "calculix"`, when a case runs, then the result is cross-checked against the built-in solver.
- [ ] AC-R81.2 Given CalculiX is missing, when the case runs, then the exit code is 2.

## R82. Modal analysis extension (✅ v1.4.0, #138)

- [ ] AC-R82.1 Given a scenario with an excitation frequency near a natural frequency, when the modal check runs, then it is flagged.

## R83. Monte Carlo tolerance stack-up (✅ v1.4.0, #142)

- [ ] AC-R83.1 Given declared deviation distributions, when the Monte Carlo stack-up runs, then it reports the expected scrap rate and the most sensitive dimensions.
- [ ] AC-R83.2 Given no distribution, when `check_stackup` runs, then worst-case and RSS stay the default.

## R84. FMEA register (✅ v1.3.0, #129)

- [ ] AC-R84.1 Given `fmea.json`, when `audit` runs from a fresh signed receipt, then a failure mode is PASS only when every named check ran and passed, FAIL when any failed, otherwise UNVERIFIED.
- [ ] AC-R84.2 Given a failure mode with no linked check, when `audit` runs, then it is UNVERIFIED.

## R85. Tribology (`scad-tribology`)

- [ ] AC-R85.1 Given a material pair with cited data, when friction, bearing L10 life, gear contact stress, wear or preload loss is checked, then the record cites the data source.
- [ ] AC-R85.2 Given a material pair without cited data, when such a check runs, then it gives no PASS.

# v1.5 standards and exchange R86–R89

Source: `VISION.md` v1.5; shipped items per `CHANGELOG.md` 1.4.0 and 1.5.0.

## R86. STEP in levels (✅ v1.5.0)

- [ ] AC-R86.1 Given STEP fixtures for each level (simple solids, curved surfaces, assemblies, part ids and transforms, materials, PMI), when `import-step --json` runs, then each level's test passes.
- [ ] AC-R86.2 Given a mesh source, when `export-step --stl` runs, then it requires `--deviation-mm` and writes a faceted model labelled with that deviation.
- [ ] AC-R86.3 Given a B-rep source in an OCCT build, when `export-step --step` runs, then analytic surfaces are kept; without OCCT the mode exits 2.

## R87. quiddity spike (✅ v1.5.0, #183)

- [ ] AC-R87.1 Given generated through holes, when the spike runs, then the false positive and false negative table is recorded in `bench/quiddity-spike/REPORT.md`.
- [ ] AC-R87.2 Given the spike result, when the decision is read, then no dependency was added.

## R88. GD&T checks and NIST test models (✅ v1.5.0, #178)

- [ ] AC-R88.1 Given the 18 NIST AP242 files, when semantic GD&T rules run, then every file passes.
- [ ] AC-R88.2 Given a PMI with a wrong datum count, when it is checked, then the CAx-IF Table 12 check fails.

## R89. Thermal adapters (✅ v1.5.0)

- [ ] AC-R89.1 Given a free cube with isotropic or orthotropic expansion, when CalculiX runs at mesh sizes 5 and 2.5 mm, then each axis matches alpha·L·dT within relative error 1e-3 and the von Mises stress stays below 0.01 MPa (reworded 2026-12-12: 1e-13 is below FEA round-off).
- [ ] AC-R89.2 Given a thermal `gap` case, when it is judged, then FAIL is given only with convergence evidence.

# v1.6 manufacturing R90–R93

Source: `VISION.md` v1.6; shipped items per `CHANGELOG.md` 1.6.0.

## R90. Manufacturing profiles as versioned data (✅ v1.6.0, #187)

- [ ] AC-R90.1 Given `check-printability --profile <id>`, when it runs, then output starts with `PROFILE <id> <version>` and records name the profile.
- [ ] AC-R90.2 Given a bad profile file, when it is loaded, then the command exits 4.

## R91. Slicer and G-code gate (🟡 v1.6.0, #199; real slicer output not yet tested)

- [ ] AC-R91.1 Given sliced G-code with type comments, when `check-gcode` runs, then support extrusion, the longest bridge move and the first layer are checked against the profile.
- [ ] AC-R91.2 Given G-code without type comments, when `check-gcode` runs, then it exits 2, never PASS.
- [ ] AC-R91.3 Given real output from a pinned slicer, when `check-gcode` runs, then it gives the expected verdicts.

## R92. Print orientation search (✅ v1.6.0, #197)

- [ ] AC-R92.1 Given a part, when `orient-print` runs, then each candidate orientation gets one ADVISORY record with overhang area, bridges and bed footprint, ranked.
- [ ] AC-R92.2 Given a best candidate that is unverified, when `orient-print` runs, then it exits 2.

## R93. 3D diagnostic viewer (✅ v1.6.0, #201)

- [ ] AC-R93.1 Given a result JSON, when `view` runs, then it writes one offline HTML page with parts that have a FAIL record shown red and stale ones amber.
- [ ] AC-R93.2 Given geometry whose sha256 changed or a path outside `--root`, when `view` runs, then it is shown STALE or not read, and the command exits 2.

# v1.7 durability and independent comparison R94–R97

Source: `VISION.md` v1.7; shipped items per `CHANGELOG.md` 1.7.0.

## R94. Fatigue life over a duty cycle (✅ v1.7.0, #206, #207)

- [ ] AC-R94.1 Given a `fatigue_life` case with load blocks, when `check-metal-strength` runs, then it reports Basquin S-N life and Palmgren–Miner damage and names the most damaging block.
- [ ] AC-R94.2 Given aluminium without an explicit S-N curve, or a torsion case, when it runs, then the case is rejected.

## R95. Independent comparison (`compare`) (✅ v1.7.0, #208)

- [ ] AC-R95.1 Given MEASURED records and a CSV or CalculiX `.dat` reference, when `compare` runs, then PASS needs |E| + U ≤ tolerance, FAIL needs |E| − U > tolerance, otherwise INCONCLUSIVE.
- [ ] AC-R95.2 Given a `.dat` without `--ccx-units`, or a reduction mismatch, when `compare` runs, then it exits 4.

## R96. Design variant search (`variants --grid`) (✅ v1.7.0, #209)

- [ ] AC-R96.1 Given a factorial grid, when `variants --grid` runs, then each variant is PASS, REJECTED with the first blocking check named, or PROVISIONAL.
- [ ] AC-R96.2 Given a grid where no variant passes, when it runs, then it exits 3.

## R97. Service access (✅ v1.7.0, #210)

- [ ] AC-R97.1 Given `maintenance.json`, when `check-service-access` runs, then each declared tool sweeps its straight approach path and PASS records carry the min(d) − spacing/2 − eps bound.
- [ ] AC-R97.2 Given a removed part without its own removal path, when it runs, then the verdict is INCONCLUSIVE.

# Later, under conditions R98–R105

Source: `VISION.md` "Later, under conditions" and `docs/roadmap-v2.md` "Not part of v2.0". None of these may start
before its stated condition is measured. The viewer as a product, CFD, topology optimisation and a parameter
optimiser are separate products and get no stories here.

## R98. GPU compute backend

- [ ] AC-R98.1 Given a proposal for `scad-compute`, when it is reviewed, then it meets R32 (profile, speedup with transfer cost) and a single machine was measured to be the bottleneck.
- [ ] AC-R98.2 Given a GPU backend, when it runs against the `-cpu` reference, then every final verdict matches the CPU f64 verdict.

## R99. Published crates

- [ ] AC-R99.1 Given a crate proposed for publishing, when it is reviewed, then its API has been stable for a release and a registry check shows the niche is still empty.

## R100. Stale-evidence detection

- [ ] AC-R100.1 Given an `approved.json`, when any input behind its verdict-cache sha256 keys changes, then the approval is flagged stale.

## R101. Worst-case search over the tolerance interval

- [ ] AC-R101.1 Given a declared tolerance interval, when a check runs in worst-case mode, then it searches the interval and reports the worst value, not only the nominal.

## R102. QIF export of measured characteristics

- [ ] AC-R102.1 Given measured characteristics, when they are exported, then the file validates against the QIF (ISO 23952) schema.

## R103. Per-printer and per-material calibration profiles

- [ ] AC-R103.1 Given a calibration profile for a printer and material, when `check-printability` uses it, then its limits come from that profile with the measurement source named.

## R104. P31 creep and relaxation

- [ ] AC-R104.1 Given a cited creep data source, when a creep case runs, then the record cites it; without one, the case gives no PASS.

## R105. P57 drawing parity rest

- [ ] AC-R105.1 Given the remaining drawing parity cases, when the drawing checks run, then each matches its reference output.
