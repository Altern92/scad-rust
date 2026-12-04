# OpenSCAD CAD Skills parity

Base scad-rust v0.1.0 at 161259c. Reference openscad-cad-skills at 3fa5f1f. The application and new functionality use Rust.

| Phase | Work | Acceptance | Status |
|---|---|---|---|
| Before remaining changes | Benchmark the installed skill against the frozen Rust development snapshot | Compare native Windows CLI timings, same input geometry, seeded positive and negative verdicts, numeric references and fresh/repeated end-to-end runs. Record the installed revision and the newer upstream comparison separately. | Complete |
| 1 | Correct the motion sweep for required clearance | A positive global or pair clearance uses the full declared sweep. The reproduced false PASS fails and zero-clearance periodicity still works. | Complete |
| 2 | Port depth-aware holes, bearing seats, and the bore contract | Preserve existing declarations. Check new hole and seat intervals continuously and distinguish invalid inputs, obstruction, and unavailable measurements. Verify clean and obstructed geometry. | Complete. Volumetric checks and diameter inference are covered by the Rust workspace and upstream fixtures. |
| 3 | Complete DXF/SVG details and section visibility | Both formats repeat verified hole callouts in eligible details and draw visible retained edges behind the section. Verify positive and clipped cases. | Complete for the upstream fixtures |
| 4 | Synchronize templates and provide native portable GenKit | Match the current input schema and generate standalone and composed projects that render after relocation. | Complete. Twelve standalone cases and all three upstream composite input tests passed. Windows rendered both parts and the assembly after relocation. |
| 5 | Align skill distribution and validation workflows | Cover plugin install, organic examples, CI and reference regressions, and evaluation provenance. Document the Rust STEP interface and appropriate render caching behavior. | Complete locally. Install and organic controls passed on Windows and Linux. The GitHub Actions workflow is configured and awaits its first hosted run. |
| 6 | Integrate and verify | Run targeted upstream regressions and Rust workspace tests, then verify the affected Windows/Linux release paths. | Complete. 187 Rust tests passed. Both extracted x64 archives passed executable and STEP tests and matched their SHA-256 files. |

## Deliverables

The benchmark and verified native archives are in the workspace under `deliverables/scad-rust-parity-benchmark` and `deliverables/scad-rust-parity-release`.

## Follow-up against the upstream work queue

The follow-up uses main `3fa5f1f`, the open upstream PRs, and `bench/AGENT_WORK_QUEUE_2026-12-02.md`.

| Work | Acceptance | Owner |
|---|---|---|
| P62, P79 | Solid containment fails both collision paths, a legitimately hollow cavity stays clear, and bevel undercut reports an advisory. | Containment subagent |
| P80, P81 | Restricted drains and seated, floating, and embedded nuts produce their process or geometry verdicts. | Printability and fasteners subagent |
| P64, P78 | Demonstrably ambiguous mesh resolution is inconclusive, and entrance obstruction or a rotated slab cannot masquerade as a valid bore or attachment. | Measurement subagent |
| P61, P84 | Deterministic cache inputs may be reused and mutable assets, external fonts and uncertain randomness bypass the cache. | Main agent |
| P65, P66, P76 | Downstream checks use this run's positioned parts, receipts require hashes and record checker status, and a matching digest alone does not grant human approval. | Main agent |
| P70, P82, P83 | Verify the native toolchain, actual examples and failure messages against their expected measurements. | Integration |
| P68, P37, P57 | Identify the existing single-part route and pending benchmark or drawing acceptance criteria, then exercise the applicable cases. | Integration |

### Remaining acceptance

- P37. The Rust mass gate has deterministic CSWA controls and a wrong-hole
  rejection. An official MUSE or Parametric CAD Bench v3 end-to-end result
  still requires the benchmark's native model format and an evaluator run.
- P68. The local three-pair Windows pilot measured the CLI routes for one
  fixed part. The four-mode agent experiment across a simple part, a
  mechanism, and an organic model still requires a connected agent runner
  with command and render telemetry.
- P57. SVG/DXF readback, the linked nominal, grouped ordinate routes and
  inch annotation have targeted checks. General text-over-line checks and
  further ASME-specific symbols remain outside that verified rendering scope.

## Errors Encountered

The v0.1.0 release reproduced a false PASS with positive clearance and teeth: 4. A six-value EXPECTED_HOLE marker was rejected.

The motion verification helper initially assumed python3 was on the isolated fixture PATH. It now uses the existing reference interpreter. The Rust executable detected the collision in both runs.
