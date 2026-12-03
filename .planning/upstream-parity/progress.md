# Progress

- Opened parity development against upstream 3fa5f1f on 2026-12-03.
- Assigned independent ownership for motion, hole/seat/bore checks, and drawing outputs. The main agent owns planning, integration, and verification.
- Motion sweep unit tests passed. The CLI reproduced the formerly missed interference with teeth: 4, completed the full 360-degree sweep, and exited 3. The JSON result confirmed the full range and the collision near 180 degrees.
- Synchronized the assembly and joints template wording with current Rust behavior and updated physical calibration and FEA guidance.
- Added native emit-part CLI wiring and an end-to-end portable-output test. The GenKit module is under implementation.
- Standalone GenKit passed the CLI portability test. All 12 standalone samples covering the eight supported kinds generated, rendered after relocation, and passed native validation.
- The new hole-depth, bearing-seat, and declared-bore reference fixtures passed against the compiled Rust CLI. Bore diameter inference and exact volumetric equivalence remain open.
- Verified the section visibility fixture in both SVG and DXF. The detail fixture exposed a duplicate diameter label. The generic dimension renderer now leaves this label to the detail renderer, with the exact fixture queued for recheck.
- The first workspace run surfaced a panic when the optional regex capture was absent and a diagnostic wording regression. The parser now accesses the optional capture without requiring it, and the bore diagnostic retains its previous wording with the added gauge label.
- The final initial-increment verification passed the workspace suite, the four upstream CLI fixtures, and the Rust section-view reproduction. The drawing detail fixture found one diameter label and detected the displaced hole centre.
- The frozen native Windows snapshot passed 8/8 checker controls. Installed skill 84c2bd5 passed 7/8 and missed the motion defect. Upstream 3fa5f1f passed 8/8. The direct and dynamics timing data are saved under deliverables/scad-rust-parity-benchmark. The repeat pipeline benchmark is finishing under a separate process.
- Started bore, composite GenKit, and distribution work after the primary benchmark. The release executable is being prepared as 0.2.0. Installed benchmark sources remain in place.
- The native Windows benchmark is complete. Installed validate --all took 92.40 s cold and 71.53 s on repeat, compared with 1.47 s and 1.58 s for the frozen Rust snapshot. Both reported identical counts for 34 checks in all 8 pipeline invocations.
- A 96-section Manifold volume gauge and 72-ray seat inference are implemented. The offline workspace probe is running with parity-bore-preflight.log in the scad-pinned-oracle scratch directory.
- Native composite GenKit, recursive custom-kit bundling, plugin metadata, organic assets, and the isolated installer are in integration. The release drivers in scad-pinned-oracle are build-parity-release-linux.sh, link-win-static-runtime-parity-release.sh, and smoke-package-parity-windows.ps1.
- The Linux packaging helper produced a correctly named test archive from the previous runnable binary. Final platform packages use the 0.2.0 source snapshot.
- The final Linux release passed 187 Rust tests, four targeted upstream geometry and drawing fixtures, the SVG/DXF section fixture, twelve standalone GenKit fixtures, and the three upstream GenKit input contract tests.
- Native Windows installed from the checked 0.2.0 archive and rendered both GenKit parts and their assembly after relocation. It passed STEP box and pinned compound, cylinder, and plate roundtrips, along with UTF-8 mixed STEP/SCAD assembly, validation receipt, and collision checks.
- Both platforms passed the isolated three-skill install, the refusal to replace existing directories, the explicit replacement, shared reference preservation, and paths with spaces. Both rendered the positive organic fixtures, rejected the two deliberate proportion violations, and verified the snap base.
- The Windows compatibility entry point now forwards spaced paths and the native checker exit code through subprocess. The CI job pins the OpenSCAD snapshot and BOSL2 fixture revision used for local verification.
- Copied the verified Windows and Linux x64 archives and SHA-256 sidecars to the workspace deliverables. The release was exercised locally. The hosted CI job awaits its first GitHub run.
- Opened a follow-up covering the public work queue and eight open upstream PRs. Delegated containment/bevel/drawing, drain/fasteners/diagnostics, and mesh resolution/bore/attachment to separate Luna workers.
- The first follow-up Linux release workspace run passed the new gear reference test and receipt regressions. It found three P80 failures: the 2 mm opening was missed, a sealed cavity unit test could not find a trapped core, and the extra spatial index violated mesh reuse. Assigned the common root cause and reuse correction to the P80 worker.
- Native Windows baseline 0.2.0 validated the updated gear model in a spaced path. It reported 38.845 mm centre distance, 202 positions, 0.139 mm minimum clearance, and zero failed/inconclusive checks. Linux and Windows CI now target the same geometry and canonical receipt-source contract.
- Added Rust support for explicit mass percentage tolerances and their approved limits. Added upstream CSWA Q3–Q6 solid mass fixtures plus the wrong-diameter control. The public agent benchmark and the controlled four-mode agent experiment remain distinct from deterministic reference tests.
- Native Windows candidate passed Q3–Q6 mass checks and rejected the wrong Ø16 geometry at 923.539 g. It returned inconclusive for the 12-facet hole, passed the 128-facet hole, warned or failed on the 2 mm drain according to print process, and passed the 4 mm outlet in all three modes. The candidate gear validation and signed schema-2 receipt passed on Windows.
- A three-pair Windows single-part pilot found the new drain check slowed full validation of a straight-through coupon. A constant-section extrusion proof is being added to avoid voxel sampling for that geometry, then the pilot can be repeated on the final candidate.
- Public P37 benchmark formats require editable CadQuery/OCCT assembly evidence or a native FreeCAD history and their respective evaluators. The available local Codex CLI reports no active login for the controlled P68 agent run. No official agent benchmark result has been inferred from the native fixture data.
- The through-extrusion proof removed drain voxel sampling for the straight-through coupon. In three fresh Windows pairs, full validation moved from 8.16 s to 0.61 s median, while the optimized single-part command measured 0.64 s. The two raw runs and harness are in the benchmark deliverables.
- The final native Windows executable generated and rechecked an inch-annotated SVG and DXF from a translated plate. Grouped hole ordinates had extension lines, DXF geometry was declared in millimetres, and an edited dimension failed positive readback verification. The corresponding WSL test assertions were corrected to match valid SVG path serialization and the exact title text.
- The final Linux release workspace run passed 210 Rust tests with zero failures. These include the spaced-path gear example and receipt, CSWA reference masses, narrow and wide drainage controls, clearance and attachment regressions, and inch and ordinate drawing tests. Native Windows drawing, gear and receipt checks passed locally. The configured hosted Windows/Linux CI still awaits execution on GitHub.

## Frozen Python parity (2026-12-03)

- Published Rust review branch `agent/frozen-python-parity` at `daed6a2` and 39 checker mappings plus the provisional report in upstream `agent/rust-parity-review`.
- Recorded 36 local cases per platform. Linux Python replay matched all 36. Windows baseline exposed duplicated Git Bash temporary paths. Full Actions corpora are still pending.
- Added Rust diagnostic parity for STEP skip, collision query summaries and 3D gauge quantities. Added STEP header assertions for the two surviving pilot mutations. Post-fix replays and mutant reruns are in progress.
- The Windows timing pilot reran 10 matched cases three times per implementation on the same host. Medians were Python 36.59 s and Rust 12.74 s.

### Resume checkpoint

- Published `cbae77b` (diagnostics and STEP survivor tests) and `542bd2f` (printability build volume) on `agent/frozen-python-parity`. Published the checker map and interim report on upstream `agent/rust-parity-review`.
- On the 36-case pilots, Python 36/36 and Rust 35/36 matched on Linux and on diagnostic Windows records with corrected capture paths. The only remaining diagnostic mismatch is Python labeling a 0.0161705 cubic-mm bore obstruction as mm. The analytical result is 0.016170537 mm³ and both return FAIL.
- Timed the 35 matched Windows records serially at Python 145.60 s, Rust 32.32 s. Six scoped mutants were killed after reruns. This is a sample from the inventory.
- Five Python build-volume records matched Rust on Linux and Windows. New P38 surface and layer code is still undergoing WSL verification. Reference capture has three printability shards of 5, 12 and 27 cases.
- The latest Actions run still shows in progress and zero published artifacts. The freeze PR and full-corpus evidence are dependencies for promotion.

### Published P38 verification

- Rust review branch `agent/frozen-python-parity` now points to `698cf6f`. The P38 candidate matches 44 captured inputs in both Linux and native Windows replay. Linux release workspace reports 214 passing tests.
- The upstream `eebd107` path fix enabled all 36 Windows fixtures to be replayed untouched. Python matches all 36 and Rust matches 35. The sole mismatch is the existing bore unit label.
- Scoped mutation results are seven killed and zero surviving. The full inventory has not been run.
- Same-host Windows subset measured Python 145.60 s and Rust 32.32 s. The WSL cantilever-with-pockets direct case measured Python 13.02 s and Rust 0.78 s, with identical geometric measurements and exit status.
- The full GitHub Actions corpora have zero published artifacts and freeze PR #21 is still open. Keep Python as the default until the full replay and mutation criteria are met.

### Official archive verification

- Downloaded both artifacts from Actions run `47062743114` and verified their SHA-256 digests. The CI Python replay differed on 113 of 7,039 Linux records and 660 of 4,287 Windows records. Baseline Rust raw replays run with the pinned `698cf6f` binaries.
- SHA-256 provenance comparison found 2,050 changed primary scripts on Linux and 1,226 on Windows. The 246-record Linux diagnostic on `698cf6f` had 179 matches, 65 mismatches and two execution errors. Of all 67 differences, 52 used modified scripts and 15 used pinned scripts.
- Published `39463fa` for nested rules gate markers. The two exact archived rules cases now match, and the focused rules mutant was killed. Total scoped mutation results are eight killed, zero surviving.
- Fixes for attachment locality, legacy DXF, unverified fasteners and subfeature help are in combined Linux and Windows verification. Report exact case outcomes and publish the verified candidate to the Rust review branch.

### Published native parity candidate

- Rust review branch `agent/frozen-python-parity` points to `a76da94`, which includes native attachment, DXF and fastener improvements and the frozen aggregate validation output policy. This is a review branch. `main` and the Python implementation were untouched.
- The preceding source wave, before separating printability diagnostics from aggregate validation, passed 217 Linux release tests. The exact `a76da94` workspace replay is running on Linux and the native Windows build is running. The targeted DXF and attachment mutation runs were launched in isolated copies.
- The Linux attachment fixture matches after the fix. On native Windows, five of seven selected Linux inputs match, including attachment, both DXF and both subfeature-help cases. The native Windows sample from its own archive recorded Python 10/18 and Rust 11/18.
- The local 132-record mechanical pilot exposed nine differences with `698cf6f`, of which seven were aggregate validation check output. A repeat with the final candidate is queued.
- The original worm gear sample timed out after 360 seconds with `698cf6f`. A separate local performance experiment changes only contact query prediction and is pending focused tests and a timed archived replay. This experiment is outside the published candidate.

### Native candidate verification

- Confirmed `a76da94` passed all 217 Linux release workspace tests, compiled for Windows and ran natively. All seven exact Linux archive cases selected for the new fixes match with this revision. Both targeted local aggregate validation cases now match.
- The exact Windows candidate matches 11 of the 18 focused Windows archive records. The same pinned Windows Python environment reproduced 10 of those 18 records. This is diagnostic evidence, with original CI reference discrepancies independently recorded.
- The upstream report branch `agent/rust-parity-review` points to `abc09d4`. Two original full-corpus replay processes are still active for the older `698cf6f` binaries. The full local mechanical replay is running for `a76da94` separately.
- Five motion-sweep unit tests passed with the unpublished zero-prediction experiment. Run and inspect the exact archived worm record before deciding whether to publish it.

### Motion-sweep verification and local mechanical replay

- Rust review branch `agent/frozen-python-parity` now points to `3a167b5`. Limiting the prediction for a penetration-only query to zero kept the Boolean containment fallback and passed all five focused motion tests.
- The published patch matched official Linux worm gear record `1796285927566008227-26c11803`. Same-machine sequential timing was 9.61 seconds for Rust and 74.09 seconds for frozen Python. Both matched their archived verdict and quantities. The old Rust candidate exceeded 360 seconds.
- The final mechanical replay matched 131 of 132 records with `a76da94`, up from 123. The lone remaining case is a non-JSON `NaN` value in `position_tol`. Both checkers reject it with exit 4. The Python diagnostic repeats a 0 mm threshold.
- Report branch `agent/rust-parity-review` points to `7c0fb53` for those full mechanical and Windows subset results. Publish the motion timing and any completed mutation results in a follow-up.

### Windows package and final verification

- Rust review branch `agent/frozen-python-parity` points to `c09703a`. The fastener checker now finds `references/inserts.json` through the same skill asset resolver used by strength. Windows native package diagnostic improved to 14/18 with all four fastener cases matching. The four remaining rules records expected exit 1 without a verdict. The Rust package actually ran them and reported two pass and two fail outcomes.
- Exact `c09703a` Linux release workspace tests completed with 218 passes. The deployed binary location regression passed. The two new targeted mutants for DXF decoding and attachment locality were killed, bringing the evidence to 10 killed with zero surviving targeted mutations.
- Started full original Linux replay `54502` and Windows replay `73015` with `c09703a`. Output files `official-linux-rust-packaged-final-full.json` and `official-windows-rust-packaged-final-full.json` are in the scratch stage. Windows uses the upstream path repair and the pinned Python scripts. Both runs use the original GitHub archive inputs.
- Python CI still differs from its own archived reference on 113 Linux and 660 Windows records. The full-corpus and mutation promotion gates remain open.
- Published the verified test counts, packaged Windows sample, benchmark, and corpus status in upstream report commit `c02ca72` on `agent/rust-parity-review`. Both latest full replay sessions were still running at the last check.
