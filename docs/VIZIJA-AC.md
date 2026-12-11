# scad-check v2.0 release criteria R1–R7

Source: `docs/roadmap-v2.md` ("v2.0 release criteria", set 2026-12-09). This file restates each criterion as
Given/When/Then acceptance criteria for the agent-bus Spec & Verification Hub. It adds no new scope: when this file
and the roadmap disagree, the roadmap wins and this file is corrected. Boxes are ticked only by the verifier
from a recorded run, never by hand.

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

- [ ] AC-R6.1 Given the mutant runs for collisions, motion sweep, fasteners, printability and every v1.8–v2.0 checker, when the results are read, then every FAIL→PASS mutant is killed by a test or written down as equivalent with a reason.
- [ ] AC-R6.2 Given the mutant run script, when it is re-run on the same commit, then it reproduces the recorded survivor list.

## R7. Speed

- [ ] AC-R7.1 Given `examples/gear_reduction` with unchanged inputs, when `validate` runs warm after a cold run, then the warm wall time from the result JSON timings is at most 40 % of the cold run, measured in CI.
- [ ] AC-R7.2 Given one changed declaration, mesh or tool version, when `validate` runs again, then the affected checks recompute instead of reusing cached verdicts.
