# Changelog

## Unreleased (3.1)

More cases where nothing was checked no longer exit 0. A script that expects 0 from them must accept exit 2.

### Changed

- **Nothing to check is exit 2 (was 0):** `check-limits` with an empty `limits.lock`, `acceptance check` when no part has
  expected values, `check-dynamics` with masses only, `check-printability` when no limit was evaluated, `check-plan`
  without a `plan.md`, `check-service-envelope` without a `service_envelope.md`, `check-assumptions` without an
  assumptions table, and `check-scad-lint` without SCAD files.
- **`import-step`:** when the STEP file declares validation properties that could not be compared, the result is
  DEGRADED, exit 2, and names the reason (was 0). The STL is still written. A failed import is INCONCLUSIVE.
- **Damaged intervals:** a stored PASS whose measured interval has no readable lower end counts as INCONCLUSIVE in
  `requirements` coverage, exit 5 (was PASS), and `audit` reports its scenario as UNVERIFIED (was PASS). A new
  measurement with a broken interval (NaN, or the lower end above the upper) is INCONCLUSIVE.
- **Stale approval:** the JSON `verdict` of `requirements status` and `release-gate` is `DEGRADED` (was `NOT_CHECKED`).
  `data.verdict` is still `NOT_CHECKED` and the exit code is still 2.

### Internal

- A PASS inside the program now carries the number of items that were judged, and zero items cannot make one.
- Eight Kani proofs cover the verdict rules in `scad-core`. They run in the full CI.

## 3.0.0 — 2026-12-24

A check no longer passes on something it did not judge. `docs/migration-3.0.md` lists each changed exit code and what to do.

### Breaking changes

- **Combined motions:** when two or more motions move one part, PASS needs a proof for every combination, not only for
  grid positions. A clash between the old positions is exit 3; a gap too small to prove is INCONCLUSIVE, exit 5, and names
  the pair and the place (was PASS). Declared contacts without a clearance are still only sampled, and the report says so.
- **Limits that were not declared:** `check-strength` exits 2 for a spring without `max_shear_mpa` or a snap without
  `max_strain`; `check-fasteners` exits 2 for a fastener without a `drive_type` (both were 0). The new
  `installed_before` list on a screw names parts that go on after it is driven, so they do not block its tool.
- **Stackup Monte Carlo:** a sampled PASS whose worst case leaves the limits is INCONCLUSIVE, exit 5, unless every link
  uses measured `samples_file` data (was PASS).
- **Nothing to check:** `check-fits` and `check-assembly-sequence` exit 2 when they checked nothing (was 0).
- **Tip-over without a density:** `check-behavior` no longer takes 1.0 g/cm³ for a body with neither `mass_g` nor `density`.
  It judges every density from 1.0 to 7.85: exit 5 when only some of them tip the assembly over (was PASS).
- **Excused parts still block:** in `check-assembly-sequence` a part under `inserted_before` or `flex` is excused from its own
  removal only. If it is in the way of another part, that part is trapped (exit 3, was 0). A part that one other part holds
  on every side, such as a printed-in magnet, moves with that part; when it is under `flex`, it bends out of the way.
- **Spring ends:** the solid length of a spring is `(N_t + 1) d` unless the case says `"ends": "ground"`, so a spring near
  coil bind can now FAIL.
- **MCP:** `isError` is also `true` for exit 4 (a wrong call). FAIL, not checked and inconclusive are still results.
- **`conformance` uses the common exit codes:** 3 on FAIL and 5 in the uncertainty zone (was 1 and 2).
- **release-gate:** an INCONCLUSIVE or FAIL check that no requirement selects blocks the release and is named, also when it
  wrote no record. Select it with a requirement and an approved waiver to accept it.

### New

- **What a PASS means:** `docs/trust.md` says what a PASS promises, what it takes on trust and which holes are known.
- **Agent repair loop example:** `scad-modeler/examples/agent-loop/` runs an LLM (any OpenAI-compatible endpoint,
  or a local command) that writes `.scad`, feeds back only scad-check's FAIL/INCONCLUSIVE lines, and compares it
  with a one-shot baseline (`bench.sh`, which refuses a real endpoint without `--i-accept-api-cost`). Tested offline
  with a stub; no real model has been run. The 11 tasks are all pin-in-bore fit exercises, so they show the
  mechanism, not a broad benchmark (#352).
- **Approval freshness (D1, AC-R100.1):** `approval approve` writes a signed `freshness` manifest into
  `approved.json`: OpenSCAD libraries resolved outside the project (OPENSCADPATH, `libs.lock`), material files the
  records read, the requirements profile, the scad-check version and the OpenSCAD version (plus Gmsh, CalculiX or a
  slicer when a record used them). `approval verify` checks it before the re-run and fails with exit 3 naming each
  changed or unavailable input and the records and requirements that depend on it; `approval status` reports
  STALE. Approvals written by 2.0/2.1 still verify, and status says they have no manifest. Upgrading scad-check
  makes approvals written by the previous version stale by design: re-approve after checking the changes (#351).

### Fixed

- **Modal check:** every mode is judged with its own mesh convergence, not with that of mode 1; an unconverged mode near an
  excitation is inconclusive.
- **Bending at the support:** `check-strength` judges a beam load at the support itself, not 0.2 mm from it.
- **motion-sweep:** the gear-period shortcut is not used when a part turns about two different axes.
- **Collision records:** a clean pair whose name ends like that of a failing pair (`arm`, `forearm`) is no longer marked FAIL.
- **Wear:** a PV limit measured in a steel housing is named as such, because a printed housing removes heat worse.
- **Press fits in the assembly sequence:** a declared `press_fit` opens a path only while the overlap stays at the
  static interference. A rivet with two heads is now trapped (exit 3), and a headed pin is
  no longer said to leave head first through its hole.
- **`check-fits` on hollow pegs:** a bushing, bearing or sleeve is measured on its outermost wall, not on its bore. A
  ring too big for its hole now fails (exit 3) and a tube that fits now passes.
- **Broken input of `check-fits` and `check-assembly-sequence`:** a `--joints` or `--positioned` path that does not
  exist, and a `fit` without `pair`, are usage errors (exit 4) instead of a pass over nothing.
- **Covered host holes:** `check-fasteners` missed a host hole covered by a mounted part when the contact face was large
  (a 1.2 mm hole under a 600 mm bracket) or was a small foot of a large part, and exited 0. It now follows the host's
  own hole edges, so the result no longer depends on the size of the face or of the part. A project that passed with
  such a hole now fails with exit 3; list the hole in `covered_ok` if it is intended.
- **Printability:** wall thickness is also measured next to the corners of large faces, so a tapered blade FAILs at
  its thin end; the in-place gap is the exact distance between the meshes, so two crossing edges are seen; and
  `--max-thick` coarsens its grid instead of giving up on parts just over the sample budget.
- **Hole depth:** `check-features` also sections the bore just above and below every vertex level on its wall, so an
  oversize band shorter than the section step FAILs. More than 2048 sections is INCONCLUSIVE.
- **Coarse holes:** feature discovery finds holes of 8 to 18 facets, so `audit` lists undeclared bolt holes of about
  5 mm and up at OpenSCAD's default resolution. A 6-facet hole still looks like a nut pocket and is not listed.
- **motion-sweep:** two parts of a driver group are skipped only when all their drivers are the same; parts driven by
  more than one motion are also checked on a grid of combined positions; a driver `type` other than `revolute` or
  `prismatic`, `"motion": null` and a top-level `"motions"` are usage errors (exit 4) instead of a silent PASS.
- **Validation cache:** cached verdicts and render records in `build/.cache` are signed with the receipt key, so an
  edited entry or a swapped mesh is measured again instead of ending in a signed PASS. Entries written by older
  versions are measured once more. Warm runs take the same time.
- **Imported files behind a computed name:** when an `import()` or `surface()` name is not a plain string, the receipt
  covers every importable file in the project, so a changed mesh blocks release-gate (exit 2). Such projects must be
  validated again after a new STL, PNG or similar file is added. With plain names nothing changes.
- **Fastener records:** `check-fasteners` hashes the meshes it measured, not same-named files in the working directory.
- **Stop hook:** a receipt signed by hand behind `env` or variable assignments is seen, and the approval message shows
  the lock and the minimum quote length in the right places.
- **FMEA cover:** `env`, `receipt`, `declarations` and `limits` no longer count as a check that covers a failure mode; an
  entry covered only by them is UNVERIFIED.
- **Approval freshness:** the model hash follows symlinks inside the project, and the manifest searches the same library
  folders as `validate`.
- **release-gate:** a FAIL record that no requirement of the specification selects blocks the release (exit 3) and is
  named; a stale `approved.json`, a changed material table or a `SCAD_CHECK_TODAY` earlier than the receipt gives exit 2.
  `approval approve` names such records too, and `approval status` exits 2 when the evidence is stale.
- **Weld and fatigue strength:** electrode names such as E7018 read as class 70 (unknown classes are exit 4); a weld line
  loaded along its length carries the bending; a moment about a line's own axis is FAIL; fatigue keeps
  the mean torsion when the normal mean stress is compressive; a notch factor below 1, a notch sensitivity outside 0-1
  or a minimum bolt load above the maximum is exit 4.
- **Formula citations:** every formula registry entry now names an edition, version or date and a clause, and the
  check runs in CI. 16 entries were rechecked against their primary sources; GEAR-013 now cites the KHK equation for
  bevel virtual teeth, and NUM-007 says its three-zone decision rule combines two JCGM 106 clauses.
- **mcp with a closed stderr:** the `mcp` stdio server ignores errors writing its diagnostics to stderr, so a client
  that closes or never reads the server's stderr no longer makes it crash; responses and exit codes are unchanged
  (`--root` that is not a directory still exits 4) (#346).
- **Material data:** `pla_issabayeva_2023_cte` used the across-raster CTE (69.9 ppm/K) for the raster
  direction; it now uses the source's along-raster value, 71.37 ppm/K (Issabayeva & Shishkovsky 2023, second
  heating, glassy state). Thermal FEA cases that use this profile get a 2 % larger axis-1 expansion.
- **Material uncertainty is required (AC-R78.1):** the materials loader rejects a profile that has neither `*_sd`
  values nor an `uncertainty` note. The Matsika-Klossa CTE profile now carries the source's ±5 ppm/K; the
  Issabayeva and Bartosiak RVE profiles state that the source reports no uncertainty. A custom materials file
  without uncertainty is now a usage error naming the profile.
- **Beam shear and support stress:** shear comes from V*Q/(I*b) of the real section, and FEA stress at a support is
  extrapolated past the excluded zone. A solid T or I section can now FAIL where 1.5 V/A passed.
- **Scans:** `scan-deviation` needs coverage of the nominal part before it passes (`--max-uncovered-percent`, default 1);
  `scan-register` never passes with an unobservable direction or more than 5 % unmatched points.
- **Dimensions:** a part built only from straight primitives gets no tessellation allowance, so a box that is too short
  FAILs. `limits.lock` also covers `stackup.json` and indented or included `$fn`, `$fa` and `$fs`.
- **Resting contacts in motion:** a declared resting pair is searched every 0.1 mm of travel, at most 5000 probes. A clash
  shorter than that can still be missed.
- **Buried fin:** a thin feature deep inside another part no longer passes as a shallow contact.
- **Misspelled motion key:** `Motion` or `motion_cases` in `joints.json` is an error instead of "nothing to sweep".
- **STEP and PMI:** `check-step` and `pmi` no longer pass or fail for the wrong reason; declared validation properties that
  cannot be compared are INCONCLUSIVE.
- **Project boundary:** no writes or locks through symlinks, detector paths stay inside the project, and a FIFO input is a
  usage error. `check-proportions` refuses a tolerance that overflows to infinity.
- **Render timeout:** a timeout stops the whole process tree of the render, not only its parent. The sandboxed validator
  signs only runs that passed.

### Tests

- The `BUILD_DIR` override used by tests is local to the test thread and restored on drop, so parallel
  scad-checks tests no longer see another test's build directory; production behaviour is unchanged (#347).

## 2.1.0 — 2026-12-19

No exit code, `list --exit-map` entry or `cli-surface.json` command changed; verdicts for existing inputs are the
2.0.0 ones except where a line below says otherwise.

### New

- **`check-connectivity` without a source:** `--scad` is now optional, so an imported mesh (for example a building
  STL converted from IFC or DWG) can be checked on its own. A solid mesh is PASS; a closed cavity or several bodies is
  FAIL, exit 3, and the hint asks to fix the mesh instead of declaring `EXPECTED_CAVITIES`/`EXPECTED_BODIES` in a
  source file that does not exist. With `--scad` the behaviour is unchanged (#344).
- **Sliver cavities are summarised:** cavities whose largest extent is below 0.01 mm are reported as one count
  (`N sliver cavity/cavities < 0.01 mm`) instead of one size each. This also changes the note text of a PASS whose
  declared cavity is a sliver (#344).

### Fixed

- **Closed pipes:** when the reader of stdout or stderr goes away (`scad-check ... | head`), the command keeps its own
  exit code instead of crashing with exit 1 or 134. The `mcp` server exits normally when its stdout closes (#343,
  #344).
- **variants tool failures:** an OpenSCAD crash while rendering a variant is reported as `OpenSCAD tool failure: ...`
  with the tool's own message, not as a geometry rejection. Verdicts and exits stay as in 2.0.0: no CSG render is
  PROVISIONAL (exit 5), a crashed STL render REJECTED (exit 3) (#342).
- **FEA records:** a thermal-gap FAIL records the measured gap in millimetres when the safety factor and displacement
  do not already explain the FAIL; the uncertainty text matches the record; an INCONCLUSIVE row keeps its safety
  factor, stress and DOF count (#342).
- **Truncated tool output:** OpenCASCADE STEP import/export output that hit the 64 MiB capture limit is INCONCLUSIVE
  instead of being parsed; a truncated behaviour render or OpenSCAD `--version` probe counts as failed (#342).
- **Render directory and messages:** the OpenSCAD render honours a validated `BUILD_DIR`, and a failed render with
  empty stderr names the process exit status (#342).

### Contract

- `scad-modeler/contract/cli_defaults.tsv`: `check_connectivity --scad` is no longer required (#344).

## 2.0.0 — 2026-12-18

### Breaking changes

- **Approvals must be renewed:** `requirements.lock` approvals now bind the profile and a source/declaration digest;
  1.7 locks without them are VOID. `approval approve|status` take `--profile` (over `SCAD_REQUIREMENTS_PROFILE`), the
  quote must be at least eight characters, and approval refuses coverage that contains a FAIL (#233).
- **`checker_version` carries the build:** records, receipts and locks name the checker as
  `<scad-check version>+<build identity>` (git commit, else the executable's SHA-256) instead of the bare version, so
  a receipt or approval made by another build is stale (#227).
- **Coverage and release-gate are stricter:** a check-wide per-part requirement needs PASS for every applicable part;
  the check's own `CHECK_RESULT` joins each row and the worse verdict wins; a measured PASS whose uncertainty interval
  crosses its limit counts as INCONCLUSIVE; ADVISORY cannot satisfy PASS; receipts made with `--define` cannot support
  coverage. Receipts also hash library `.scad` files, stackup `samples_file`, `limits.lock` and `libs.lock`, so a
  change there makes coverage NOT CHECKED (exit 2). release-gate blocks on failed or inconclusive `limits`, `env`,
  `declarations` and `receipt` checks even when the profile omits them. Rows that passed in 1.7 can now be FAIL,
  UNVERIFIED or INCONCLUSIVE (#233).
- **Sensitivity requirements name the parameter and part:** in `scad_tests.json` (schema 1 and 2) a sensitivity
  `effect` requires `parameter` and `part`, which must resolve to exactly one MEASURED PASS record (#233).
- **Printability thick section:** the gate uses the proven bound sampled max + √3·pitch. A sampled value at or below
  `--max-thick` whose bound crosses it is INCONCLUSIVE, exit 5 (was PASS); the record states `min_detectable_mm` (#249).
- **Voxel-audit records:** the cavity volume interval is the proven enclosure [0, bounding-box volume] instead of
  ±pitch³; `volume_interval_mm3` and `bounds_uncertainty_mm` are removed, `sampling_pitch_mm` is added and
  `width_interval_mm` is renamed `width_sampled_mm` (#249).
- **Stackup Monte Carlo:** FAIL needs the Wilson interval's lower bound above `max_scrap_rate`; an interval that
  crosses the limit is INCONCLUSIVE (was FAIL) (#307).
- **Unhashed sources:** a PASS record whose requirement or material source has no sha256 is INCONCLUSIVE.
  Printability now hashes the profile values it used (#309).
- **Variants with requirements:** when a requirements file exists, a variant is PASS only if coverage and the evidence
  minimum would let release-gate pass without approval; otherwise it is PROVISIONAL, so `variants` can exit 3 where
  1.7 exited 0 (#260).
- **compare reduction tags:** a spec reduction that disagrees with the reference or the result record is a usage
  error, exit 4 (was INCONCLUSIVE, exit 5) (#276).
- **Motion sweep sampled pairs:** a pair checked at sampled poses gets a geometric bound (the largest vertex
  displacement between consecutive poses); PASS needs the sampled clearance minus that bound to meet the required gap,
  otherwise INCONCLUSIVE, exit 5 (was PASS). A sampled collision stays FAIL (#321).
- **FEA needs a material source:** a case whose yield is a bare `yield_mpa` has no hashed source; its record is
  INCONCLUSIVE and the command's envelope verdict DEGRADED, exit 5 (was PASS or FAIL); name a material from
  `references/materials.json` instead (#322).
- **Unhashed sources in more checkers:** a PASS from compare, collisions, motion sweep, service access, stackup or
  volume formula whose requirement or material source has no sha256 is INCONCLUSIVE, exit 5; a FAIL stands (#325).
- **`--result-json` verdicts:** model, materials, doctor, selftest, mcp, view, variants, repair and approval
  `approve --variant`/`verify` now fill `verdict` (was null); exit codes are unchanged (#324).
- **Assembly-insertion record:** `resolve` is an object `{insertion, sampling_step_mm, sampling_step_unit}` instead of
  the bare insertion array (#320).
- **Shell gates from project manifests are refused:** `check-rules --manifest <file>` no longer runs `gate:` shell
  commands from that manifest; the rule is MISSING and the verdict FAIL unless `--allow-shell-gates` is given. The
  skill's own manifest and the MCP server are unaffected; MCP never passes the flag (#328).
- **Scan deviation and motion input:** `scan-deviation` is INCONCLUSIVE, exit 5, when any scan point is unmatched (was
  PASS; a FAIL still wins), and `--max-match` at or below `--tolerance-band` is a usage error, exit 4. In the
  motion-sweep joints file, a `motion` value that is neither an array nor null is a usage error, exit 4 (was PASS)
  (#329).
- **Record readback:** a validation record downgraded to INCONCLUSIVE now makes the check's own verdict INCONCLUSIVE,
  exit 5, in check-joint-graph (unbridged pairs only), strength, metal strength and wear; a NOT CHECKED coaxial joint
  makes check-relations and validate INCONCLUSIVE; compare without full uncertainty is INCONCLUSIVE (was PASS) (#330).
- **INCONCLUSIVE exits 5:** check-service-access, check-fasteners, check-printability and check-assembly-sequence
  exit 5 on every INCONCLUSIVE reason (some exited 3). `list --exit-map` and `cli-surface.json` publish `inconclusive: 5` for every command
  whose exit map has a reason with code 5 (#331).
- **Record units:** `scan-register` (ICP RMS) and `check-joint-graph` (signed contact distance) records now use
  `unit: "mm"`; the old free-text units broke the result-schema unit pattern. `result.schema.json` now describes the
  voxel-audit component fields the code emits (`sampling_pitch_mm`, `width_sampled_mm`, see #249).

- **FEA needs a declared model-form allowance:** a non-benchmark `check-fea` case records its safety factor as the
  measurement and passes only when it declares `model_form_factor` (>= 1) in `fea.json` and
  `SF x (1 - GCI) / model_form_factor` still meets `safety`. Without the field, or with a bound below the target, the
  record is INCONCLUSIVE and the envelope DEGRADED, exit 5 (was PASS); a FAIL stays exit 3; a factor below 1 is a usage
  error. A zero peak stress is INCONCLUSIVE, and a `max_disp_mm` FAIL records the displacement in mm as `measured`.
  Record readback reaches the exit code, so a downgraded record can no longer exit 0. Benchmark cases keep their
  verdicts, but their records no longer carry `uncertainty_kind`. A GCI that cannot be computed counts as 0, so
  `model_form_factor: 1` adds no allowance (#339).
- **Wall thickness checks every face:** `check-printability --wall-samples` and `orient-print` now default to every
  face (was 1500 samples). A wall check that sampled only some faces, or whose rays still miss after three re-casts
  per face, is INCONCLUSIVE, exit 5 (was PASS); a measured wall below the limit stays FAIL; `--min-wall 0` skips the
  rays (#335).
- **G-code gate:** G-code with less than 0.1 mm of total extrusion is DEGRADED, exit 2 (was PASS), and a non-finite
  numeric word (`nan`, `inf`, also in `;Z:` comments and `G92 E`) is a usage error (#335).
- **`variants` without a decision:** with no PASS and no REJECTED variant (only PROVISIONAL), the envelope is
  INCONCLUSIVE, exit 5 (was FAIL, 3). A variant whose CSG export fails is PROVISIONAL; a crash later, in the STL
  render, still makes it REJECTED, so the result stays FAIL, never PASS. Any REJECTED variant with no PASS stays
  FAIL, 3 (#338).
- **`validate` refuses unsafe paths:** a symlinked `build/` or any symlink below it, a `BUILD_DIR` with a `..`
  component, or a build path outside the project exits 4; a missing project directory exits 4 (was 1).
  `check-fasteners` also refuses a symlinked build path (#336).

### Security

- **Sandboxed validator:** the untrusted step runs with no HMAC key mounted and writes only to an operator-private
  directory; a second step that runs no project code signs the state there and then publishes it. The project copy
  refuses symlinks and hardlinks. `run.sh` delivers only `result.json` and `.validation_state.json`. Rebuild the
  validator image: an image from before this change exits 2 (#336).
- **Bounded output:** OpenSCAD output is capped at 64 MiB and a truncated render counts as a failed render in
  validate, fasteners, model, motion sweep and behavior; OpenSCAD runs in `model` have a timeout; the MCP scratch
  directory is mode 0700; `check-fits` re-render scratch moved from the temp directory to `<project>/build/` (#336).
- **Install checksum:** `install.sh --sha256 HEX` / `install.ps1 -Sha256 HEX` verifies the binary before it first
  runs; an empty value or a missing hash tool fails closed. `install.sh` compares lowercase hex (#336).
- **Test seam out of the release binary:** `SCAD_CHECK_TEST_APPROVAL_PAUSE_MS` is honoured only in builds with the
  non-default `test-seams` feature; the release workflow fails if the string is in the packaged binary (#338).

### New checks and commands

- **Wear:** `check-wear` and the `wear` gate check bearing PV against a cited limit and Archard depth
  h = K·p·v·t inside the tested window (`materials/wear.toml`: igus G, RTP 800 POM vs 1018 steel). A source without a
  stated test temperature is taken as 23 C, so a hotter declaration is INCONCLUSIVE; records carry the sha256 of the
  material table (#216).
- **Mutation testing (H4):** every FAIL->PASS mutant left by cargo-mutants in `motion_sweep` (243) and `fasteners`
- **Wear follow-ups:** igus rows also have cited pressure and speed limits; RTP K between rows takes the more
  conservative row and the record names both; a wear budget on a PV-limit row is never PASS; `wear.json` rejects
  unknown fields and requires `motion`; one bad item no longer hides another item's FAIL; usage errors print the item
  and field; sub-zero ambient is accepted (#236, #237, #242).
- **Point clouds:** `scan-info` reads PLY (ASCII and binary), XYZ/TXT, E57 (poses applied, metres to mm) and STL.
  Corrupted PLY headers, trailing data, XYZ decimal commas and extra columns posing as normals are refused; counts of
  declared, loaded, non-finite and invalid points are reported (#222, #235, #247, #267).
- **Least-squares fits:** line, plane, circle, sphere, cylinder and cone fits match all 240 NIST Algorithm Testing
  System sets (1e-9 relative); degenerate, duplicate or planar input fails closed (#221, #230).
- **`scan-register`:** point-to-plane ICP with a condition-number check (degenerate axes are INCONCLUSIVE), a trimmed
  overlap check against wrong local minima, `--units-mm-per-unit` and a unit-mismatch refusal; more than half of the
  points dropped is INCONCLUSIVE (#228, #243).
- **`scan-deviation`:** signed deviation map after registration with statistics, unmatched points, nominal-area
  coverage, flagged clusters and colour data (#231).
- **`conformance`:** decision rule from combined standard uncertainty (JCGM 106; ISO 14253-1:2017 default), with
  `--U/--k` expanded inputs, guard bands and a per-side FAIL rule; JCGM 106 examples as golden vectors (#229).
- **Minimum-zone flatness** in metrology, compared with the least-squares plane (#238); NIST AMMT X4 CT surface
  against CAD runs end to end in Full CI with SHA-256-checked data (#267).
- **Feature model:** `model --json` lists stable IDs for holes, faces and datums (declared, discovered and STEP PMI);
  records carry `feature_id`, and schema 2 requirements can select a feature (#232). Approval stores each feature's
  quantised geometry; after a move, delete, split or merge, coverage and release-gate report UNVERIFIED (#255).
- **Requirement traceability:** `scad_tests.json` schema 2 adds `parent`, `rationale`, `method` and `status: tbr`
  and the INSPECTION evidence class; `method` limits accepted evidence and TBR blocks the release gate (#226).
- **Variant exploration:** `variants --sample lhs --ranges F --seed N --budget K` (seeded Latin hypercube) (#225);
  cheap gates run first and a cheap FAIL marks the expensive gates SKIPPED, `--no-cascade` runs all (#239, #244).
- **Variant approval and waivers:** `approval approve --variant` stores the parameters, sampler and coverage in
  `requirements.lock`, `approval verify` re-renders them; an INCONCLUSIVE variant is refused with exit 5 and nothing
  written. A project waiver file can mark non-PASS, non-FAIL rows WAIVED until its expiry date; a WAIVED row skips the
  evidence minimum (#268, #295, #301). `SCAD_CHECK_TODAY` sets the date the expiry is compared against
  (`scad-modeler/docs/waivers.md`); a caller who controls the environment can keep an expired waiver WAIVED, so
  release gates should not set it.
- **Approval rechecks inputs:** `approval approve` holds the validate lock, re-hashes spec, declarations, sources and
  geometry before publishing `requirements.lock`, and refuses with exit 2 if any changed (#251).

### Verdict rules

- **Discretisation bounds:** `docs/discretisation-bounds.md` states what each sampled checker can miss; a sampling
  pitch is no longer reported as an uncertainty bound (#249, #295).
- **Uncertainty kinds:** records may carry `uncertainty_kind` (`enclosure`, `confidence_interval` with `confidence`,
  `coverage_interval` with `coverage_factor`, `model_form_unquantified`, `applicability_limit`); a PASS whose
  model-form or applicability interval is missing or crosses the limit is INCONCLUSIVE (#256).
- **Resolution on every sampled record:** assembly-insertion and fasteners carry `sampling_step_mm`, motion sweep its
  pose step and sampled clearance bound, scan deviation its sample count, printability wall thickness its empirical
  ray spacing (recorded only: it is not a proven bound, so it does not change the verdict) (#318, #320, #321).
- **Wear temperature:** outside the source's stated test temperature the PV verdict is INCONCLUSIVE instead of PASS
  with a caveat (#257).
- **Validated numbers:** every declared number is read through the finite-number reader that names the field (#272,
  #275); the printability clearance field and Manifold booleans compute in f64 (#282, #312).

### CLI and exit codes

- `list --exit-map` prints the inconclusive code where a command has one (#228); a table test drives PASS, FAIL and
  INCONCLUSIVE exit classes for every command (#306, #314, #319, #323).
- **Exit-map evidence:** with `SCAD_CHECK_EXIT_LOG` set every run appends command, verdict and exit; Full CI runs
  the tests and fixtures with it and fails if a judged run breaks its exit map or an exit-map entry is never reached
  (15 unreachable FAIL entries are listed with the reason) (#324).
- `view` colours parts red (FAIL), amber (stale or undecided) or grey, decided in Rust (#313).

### Records and schema

- **Timings:** `validate` adds `timings` to the result JSON and text output: per gate `wall_s` (time since the previous
  gate) and `render_s` (summed OpenSCAD process seconds, counted at the process runner so pre-renders, the CSG budget
  export and behavior renders are included). Records, verdicts, cache keys and the receipt signature do not depend on
  them; result schema 1.3 (#215).
- Result schema adds verdicts `WAIVED` and `SKIPPED`, evidence class `INSPECTION`, `feature_id`, `uncertainty_kind`,
  `confidence`, `coverage_factor` and `variant_approval`; `variants.schema.json` adds per-variant coverage (#226,
  #232, #239, #256, #260, #268).

### Performance

- **Verdict reuse:** collisions, contact geometry, assembly sequence and motion sweep verdicts are reused from
  `build/.cache/verdict` when their inputs are unchanged; INCONCLUSIVE and DEGRADED are recomputed. Warm/cold on
  `gear_reduction` 0.37 (#220). Nine verdict-cache soundness fixes (#227).
- **BOSL2 render cache:** argument-sensitive analysis of the include/use closure gives BOSL2 projects render-cache
  hits; `RENDER_CACHE_WHY` explains misses (#224). R7 reports cold and warm seconds and checks warm verdicts equal
  cold (#252).
- validate builds the engineering model once and every checker resolves names through it (#316); feature renders use
  a unique temp STL, fixing a race between same-named parts (#285).

### CI and release gates

- Push to main runs fmt, release Clippy, locked release tests and shell fixtures with tools required (#273).
- **Release tags run the whole Full CI:** steps skipped on a push to main (lint, occt, macOS, Windows and nine heavy
  Linux steps) now run for a release tag, which arrives through `workflow_call` as a push event (#317).
- **Blind planted-defect gate:** `bench/hidden` runs a defect set kept outside the repository and prints counts only;
  `release.yml` refuses to draft a release unless the recorded run matches the tag (#310).
- **fix-has-test:** ci-fast fails a PR that changes Rust source under `crates/*/src` without adding a `#[test]`,
  unless it is labelled `no-behaviour-change` (#311).
- Reference loop benchmark: five reference designs with seeded violations run in Full CI, reporting approval rate
  and median time (#265).
- The repository has no Python files, enforced by a test (#276, #310); Full CI also runs the manifold-rust feature
  tests and builds on Windows again (#248, #284, #290); apt install retries (#277).
- **Pinned CI:** every third-party GitHub Action is pinned by commit SHA and the Rust toolchain to 1.100.1 (the MSRV
  job stays on 1.98), so a new stable release cannot break `clippy -D warnings` mid-release (#337).
- **Build provenance:** release archives carry a GitHub build-provenance attestation; verify one with
  `gh attestation verify <archive> -R Altern92/scad-rust` (#337).

### Tests and mutation campaign

  (175) is now killed by a test or fixture or listed as equivalent with its reason in `bench/H4_MUTANTS.md`;
  `bench/h4_mutants.sh` and `bench/h4_rerun_missed.sh` reproduce the passes (#217, #218).

- **Mutant campaign:** an 8-shard manual workflow and a weekly in-place run (#261, #263, #264, #286); survivors in
  collisions, requirements, wear, printability, metrology, `cmd/variants` and `feature_discovery` are killed or
  recorded with a reason (#223, #234, #278, #283, #287, #288, #289, #291, #292, #294, #296, #297, #298, #299, #300,
  #302, #303). A ledger test fails when a required checker's latest row has open mutants; `bench/h4_repro.sh`
  reproduces a run (#304, #311).
- **Acceptance criteria:** the v2.0 AC tree (`docs/VIZIJA-AC.md`, `docs/spec`) links each AC to tests; partial ACs
  were moved to full with failure-path tests (#240, #241, #245, #258, #259, #270, #271, #274, #279, #280, #281, #293,
  #305, #308, #311, #313). Reference values list their provenance (#269).
- OpenSCAD-dependent tests fail instead of skipping when `SCAD_TEST_REQUIRE_TOOLS=1`; fixtures check exact exit
  codes (#334).
- Docs: roadmap and release criteria for v2.0 and the vision after it (#212, #213, #214, #219, #246, #253).

## 1.7.0 — 2026-12-09

- **Fatigue life:** `check-metal-strength` gains a `fatigue_life` case: Basquin S-N life (Shigley 10th ed. Eqs.
  6-13 to 6-16, f from the explicit curve or 0.9 for Sut <= 482 MPa) and Palmgren-Miner damage over a declared duty
  cycle, naming the most damaging block. Below Se the default is the Haibach knee (k2 = 2k-1) when some block exceeds
  Se; an explicit S-N curve continues below Se and says so. Aluminium needs only the explicit curve; torsion is
  rejected (#206, #207). Torsional endurance now uses kc = 1 because von Mises already carries the shear, which makes
  torsion results about 1.7x less conservative than 1.6.
- **Independent comparison:** `compare --result --reference --spec` compares MEASURED records with a CSV reference or
  a real CalculiX `.dat` (S, U, RF totals, eigenfrequencies, with `ip_vm_max` / `nodal_u_norm_max` reductions) in the
  ASME V&V 20 form E = S - D, U_val = k·sqrt(u_num² + u_input² + u_D²). PASS when |E| + U <= tolerance, FAIL when
  |E| - U > tolerance, otherwise INCONCLUSIVE (exit 5); the standard itself sets no pass rule. A `.dat` needs
  `--ccx-units N-mm-s`; reduction mismatches are usage errors (#208).
- **Design variants:** `validate --define NAME=VALUE` (repeatable, literal-checked) reaches every OpenSCAD call,
  including the CSG budget export, and is part of the render cache key. `variants --grid` validates a factorial grid
  (with `max_variants`) and buckets each variant PASS / REJECTED (any FAIL, first blocking check named) /
  PROVISIONAL; exit 0 when any variant passes, 3 when none does, 4 for usage. Variants run one after another (#209).
- **Service access:** `check-service-access` reads `maintenance.json` and sweeps each declared tool (and hand envelope)
  along straight approach paths against the positioned parts: the full tool against every other part, the tool minus
  its declared contact tip against the target. Clearance is proven per interval with min(d) - spacing/2 - eps; PASS
  records carry that bound. Optional actuation envelopes are checked at the target pose. A removed part without its own
  removal path is INCONCLUSIVE. No path planning or ergonomic compliance is implied (#210).

## 1.6.0 — 2026-12-08

- **Manufacturing profiles as versioned data:** `scad-modeler/profiles/manufacturing.toml` holds `fdm_generic`,
  `sla_generic` and `sls_generic` (values equal the 1.5 constants); `check-printability --profile <id>` and
  `--profile-file` select one, `--process` maps to `<process>_generic`, explicit flags override profile values, output
  starts with `PROFILE <id> <version>` and records name the profile. A bad profile file is exit 4. (#187)
- **Windows groundwork:** `.gitattributes` checks text out with LF; the MCP server uses a process group only on Unix
  (#188). Record geometry paths are `/`-separated on every OS; the test suite passes on windows-latest (827/827) (#189).
- **Windows install and CI:** `install.ps1` (Windows PowerShell 5.1) and a `windows-x64` release zip; Full CI runs
  a Windows job (Clippy, tests, zip install smoke test) and tags need it green (#192, #193, #195).
- **Print orientation search:** `orient-print` renders the part in candidate build orientations, measures overhang
  area, bridges and bed footprint with the same code as `check-printability`, and ranks them; one ADVISORY record per
  candidate; exit 0 only when the best candidate PASSes, 2 when it is unverified (#197).
- **G-code gate:** `check-gcode` reads sliced G-code (Bambu/Orca/Prusa comments, absolute and relative E) and checks
  support extrusion, the longest single bridge move and the first layer against the manufacturing profile (optional
  `support_allowed` key); `--stl` also checks the first-layer footprint. No type comments is exit 2, never PASS.
  Tested on hand-written fixtures only, not yet on real slicer output (#199).
- **3D diagnostic viewer:** `view --result <result.json> --out viewer.html` writes one self-contained offline HTML
  page (inline WebGL, no external scripts) with the meshes and records embedded; parts with a FAIL record are red,
  NOT CHECKED/stale amber; records gain an optional `location` bbox (collision overlap, printability overhang faces)
  drawn as a box. Geometry with a changed sha256 is STALE, paths outside `--root` are not read; exit 2 when any
  geometry was not loaded. The viewer computes no verdicts (#201).

## 1.5.0 — 2026-12-07

- **STEP export from meshes is faceted and says so:** `export-step --stl` requires `--deviation-mm`, writes the
  declared chordal deviation and CAx-IF geometric validation properties (volume, area, centroid) attached to the
  product shape with mm-based units; `import-step` re-checks them (#169).
- **STEP material and density:** `import-step --json` reports the MATERIAL_DESIGNATION name, density in kg/m^3 (only
  for a mass^1·length^-3 unit with known SI prefixes) and the `materials.toml` id when the name matches; `MaterialId`
  and `Part.material` in `scad_core::model` (#172).
- **STEP units and GVP:** the length unit comes from the geometric contexts, so a metre unit used only in a property
  no longer marks a mm file as non-mm; inch/metre GVP are scaled to mm; one product with several solids is checked as
  a whole (#173). GVP are read with an entity scanner, so NIST AP242 files that ruststep cannot parse are checked
  through OCCT; NIST ctc_01 volume, area and centroid PASS (#175).
- **Orthotropic thermal expansion** works: CalculiX needs an orthotropic `*ELASTIC` card next to
  `*EXPANSION,TYPE=ORTHO`; the free cube now matches alpha_i·L·dT on every axis to 1e-13 and the INCONCLUSIVE gate is
  gone (#170).
- **Exact B-rep STEP export:** `export-step --step` (occt build) rewrites a B-rep source through OCCT with its
  analytic surfaces and appends volume and centroid GVP, with no faceted label; `check-step` now also re-checks
  declared GVP. Without OCCT the mode is NOT CHECKED, exit 2 (#182).
- **Semantic GD&T rules** on the PMI read (R4, R6, R7, R8, R13, R14); all 18 NIST AP242 files pass (#178).
- **Thermal gap change:** a thermal case may declare a `gap` between two selectors; FAIL only with convergence
  evidence (#177).
- **quiddity spike** (`bench/quiddity-spike/`): 60/60 generated through holes found, no false positives; NIST could
  not be scored (no per-callout hole truth). Kept as a narrow candidate oracle for through holes only; no dependency
  added (#183).
- **Fixes:** an unproven STEP import never turns a GVP mismatch into FAIL (#174); the external benchmark passes
  `--deviation-mm` to `export-step --stl` (#181).

## 1.4.0 — 2026-12-07

Physics with evidence: FEA verdicts come with mesh-convergence proof and pass published benchmarks before they count.

- **Operating scenarios.** Declared scenarios; each one is covered by load cases or reported UNVERIFIED, with the worst
  case per scenario (#132).
- **Mesh convergence.** Richardson extrapolation and GCI over refined meshes; a result without convergence evidence is
  INCONCLUSIVE (#134). An oscillatory sequence passes only when the finest value plus half the band stays inside the
  tolerance (Stern et al. 2001) (#146).
- **FEA benchmarks gate CI**: analytic cantilever, modal frequencies, thick cylinder, plate with a hole and NAFEMS LE1
  (#135, #136, #137, #141); 3D stress-component probe (#136, #141).
- **CalculiX adapter** behind `solver: "calculix"` with cross-checks against the built-in solver (#146).
- **Modal check** couples to scenario excitation frequencies (#138).
- **Materials database** with sources, evidence class and a positive-definite stiffness check (#140).
- **Monte Carlo stack-up** with declared deviation distributions, scrap rate and sensitivity (#142).
- **Early v1.5 parts:** STEP import levels L3/L4 (assemblies, part ids and transforms in `import-step --json`, #147);
  AP242 semantic PMI reader with the CAx-IF Table 12 datum-count check (#148); uniform thermal expansion through
  CalculiX with analytic free- and fixed-bar benchmarks (#156); thermal CTE/Tg from the material profile and an
  isotropic free-cube benchmark matching alpha*L*dT to 1e-13 (#164; orthotropic expansion stays INCONCLUSIVE);
  STEP L1/L2 analytic-surface fixtures generated with Gmsh OCC (#161); geometric validation properties (volume,
  area, centroid) compared with the imported solid (#163).
- **Fixes:** the CalculiX deck wrote the first `*BOUNDARY` DOF on the keyword line, so one support was dropped since
  #146 (#164); the assembly-sequence time limit comes from `budget.json` (`assembly_sequence_seconds`, default 60),
  which removed an intermittent Full CI INCONCLUSIVE on slower runners (#165).
- **Release and CI fixes:** install.sh expects 1.4.0, missing-tool FEA tests skip without OpenSCAD (#151), LE1 on
  macOS accepts a closing-in INCONCLUSIVE inside tolerance (#153), MCP test tolerates a closed stdin (#154).
- **Security:** serde_json 1.0.154 → 1.0.157 for RUSTSEC-2026-0649 (scad-rust does not use `RawValue`).

## 1.3.0 — 2026-12-06

Mechanisms and undeclared defects: motion is checked between samples, and the validator finds what was not declared.

- **Continuous collision detection.** A benchmark first measured where sampled `motion-sweep` misses collisions
  (CCD-0, #94); conservative advancement then covers linear motion and rotation about a fixed axis (CCD-1/2, #102),
  coupled driven pairs (CCD-3, #114) and composed drivers per part (CCD-4, #118). An interval whose distance bound
  cannot stay above the required gap is split or INCONCLUSIVE, never PASS.
- **Kinematic graph.** Joints with degrees of freedom, Grübler mobility per grounded assembly (#101).
- **Assembly.** Blocking matrix along ±x/±y/±z and declared directions from collision sweeps (#96); straight-line
  insertion path per part (#113); hex-key/screwdriver envelope reaches each declared fastener, sized by the ISO 4762
  key for the thread (#104, #105).
- **Feature discovery and audit.** `discover-features` finds undeclared cylindrical holes and shafts (#107), bearing
  seats, counterbores and rectangular pockets (#112); a stepped bore whose walls together span the part counts as
  through, so real bearing seats over a shoulder are found (#123); a round bore floor is no longer a pocket (#125,
  checked on rendered STL). `scad-check audit` compares candidates with declarations and lists missing checks as
  unverified (#111). Threads and gears are not discovered yet.
- **Voxel whole-part audit** for narrow gaps and enclosed cavities, with the voxel pitch as uncertainty (#119).
- **Robust containment.** On-surface classification with exact `robust::orient3d`/`orient2d` on candidate triangles: a point on the surface is OnBoundary instead of whichever side the f64 winding sum gave (#103).
- **Joint contact records.** validate writes MEASURED joint-contact records with intervals (#108).
- **Render cache** resolves libraries the way OpenSCAD does; a part is uncacheable only when dynamic input is
  reachable from it (#110), so BOSL2 projects can use the cache.
- **`scad-check repair`.** From a failing fit it proposes a parameter change, re-renders, reruns the dependent checks
  and accepts only if the FAIL is gone and nothing got worse; protected parameters and locked limits are never touched
  (#121). A wrong declared gain is corrected by a secant through two renders. Gate measured on three validate-clean
  projects (#124): 6/6 seeded fit FAILs fixed in ≤ 2 tries, 0 regressions, 9/9 negative cases refused, self-test
  catches every proposal when validation is bypassed.
- **Component library.** Bearings from a sourced table; bearing seats name matching bearings (#123). Fastener tables
  (ISO 4762 key and head, DIN 934 and ISO 4032 nuts) come from Bossard data with source and status; a nut size missing
  from the chosen table uses the other table, then 1.8·d, each with a warning (#126).
- **For coding agents.** `AGENTS.md` and `examples/minimal_fit/`, a project `validate --all` accepts; a test shows
  each rule is load-bearing (#127).
- **Full CI fixes before the tag.** A declared contact that stays in touch (a lid turning on a plate, a slider on its
  rail) cannot be certified by conservative advancement, whose distance bound never leaves zero; such a pair now falls
  back to the sampled check and says so, instead of making the motion INCONCLUSIVE. The press-fit control of the
  seeded-defect benchmark declares its removal direction, which `assembly_sequence` needs since #96/#113.
- **Also contains (early v1.4): FMEA register** (#129). Optional `fmea.json`; `scad-check audit` links each failure
  mode to the checks that cover it, from a fresh signed `validate --all` receipt only; a mode is PASS only when every
  named check ran and passed, FAIL when any failed, otherwise UNVERIFIED. Structure only, not a safety certification.
- **Moved to v1.4:** skipping unchanged checks (incremental step 2), P65 Feature and Material types, motors in the
  component library.

## 1.2.0 — 2026-12-06

Stable output for agents and CI, and an isolated validator.

- **Result schema 1.0.** Every command writes one JSON envelope with `--result-json` (records from the Validation
  Record v2); a minor version only adds optional fields; 0.1 receipts stay readable. `CHECK_RESULT` lines unchanged.
- **Stable CLI.** `schema/cli-surface.json` freezes command names, long flags (and whether they take a value) and exit
  maps; a test rejects breaking changes and unrecorded additions (semver policy in `references/validation.md`).
- **MCP interface.** `scad-check mcp` over stdio: validate, measure, check_rules, emit_part, coverage; inputs come
  back only as untrusted data; no tool approves, signs or changes limits.
- **Parametric diagnostics.** A failing fit names its parameter, dependent parts and the clearance gain measured
  from two re-renders of that parameter, made the same way.
- **Incremental plan.** validate records per-check input hashes; `validate --since <result.json> --plan` lists which
  checks a change reruns, proven against full runs on gear_reduction. Skipping unchanged checks is planned for v1.3.
- **Sandboxed validator.** `scripts/validator/`: image with scad-check, pinned OpenSCAD, BOSL2 and Gmsh; no network,
  no compilers, non-root, read-only project, CPU/RAM/pids limits; the receipt key is mounted read-only and never
  reaches the project; trust chain in `docs/sandboxed-validator.md`.
- **Complexity budget.** Before rendering, validate checks parts, JSON nesting, motion samples, CSG nesting depth and
  boolean operations (from OpenSCAD's own CSG export), and rendered triangles after rendering; over a limit is
  INCONCLUSIVE (exit 2) naming limit and measured count; `budget.json` can raise limits, invalid values are a usage error.
- **R12 decision.** The pure-Rust boolean backend stays behind the `manifold-rust` feature: Manifold C++ remains a
  required dependency, build times were equal (29 s), so switching would not simplify install or CI.
- **Motion sweep: swallowed declared contacts** (merged before the tag, PR #93). A declared contact whose overlap at
  any motion sample exceeds 25 % of the smaller part's volume fails, as `collisions` already did for the static pose.

## 1.1.0 — 2026-12-06

One verification core: every check reads the same model of parts and joints, and results carry evidence.

- **Engineering model (P65).** One in-memory model (Part, Instance, Body, Joint, Scenario) with stable IDs
  and one name rule; validate builds it once and behavior, dynamics and drawing resolve through it. Name
  resolution is proven on a case-sensitive file system (D12). Feature and Material types moved to v1.2.
- **Validation Record v2 (P66).** fits, strength, metal strength, dynamics, dimensions, features, stackup,
  printability, motion sweep, FEA, collisions, fasteners and behavior write one record per judged result:
  checker version, geometry SHA-256, measured value with its interval, limit and its source, verdict and
  evidence class. A PASS whose geometry hash is missing becomes INCONCLUSIVE; a FAIL stays FAIL.
  Declaration-only checks (e.g. joints) keep validate's synthesized UNKNOWN/HEURISTIC record.
- **Measurement uncertainty (P64).** Intervals marked proven bound or empirical; an interval straddling the
  limit is INCONCLUSIVE (exit 5) and names what would resolve it. Mesh-vs-mesh collision results are exact
  for the STL (zero-width proven interval).
- **Formula registry.** 48 entries in `scad-modeler/formulas/`, each with source, status, units, validity,
  and a reference and negative test that run the checker's own code; `docs/formula-usage.md` maps every
  verdict-changing calculation to its ID.
- **Project tests.** `scad_tests.json` gains coaxial, motion-range and parameter-effect-direction
  requirements; coverage matrix, approval status and the fail-closed release gate.
- **Units in types.** `Length`, `Angle`, `Force`, `Stress` and frame-tagged points at the strength and
  motion-sweep boundaries.
- **Reference projects.** Plate, enclosure with lid and gear_reduction with broken variants run in ci-full.
- Fixes: printability no longer passes an untraceable result; check_features temp-file race (ci-full flake);
  behavior records hash the STL actually measured.

## 1.0.0 — 2026-12-04

- First stable release; same code as rc.2 apart from tests.
- Mutation testing (sampled) on the six critical verdict checks: 79 surviving mutants now killed by new
  tests; the tolerance gate of `dimensions` and the overlap depth of `collisions` are pinned end-to-end.
  About 64 sampled survivors remain open (tracked in `NEXT.md`, R2 residual).

## 1.0.0-rc.2 — 2026-12-04

- macOS archive: liblzma is now linked statically. The rc.1 macOS binary needed Homebrew `xz`
  (`/opt/homebrew/opt/xz/lib/liblzma.5.dylib`) and did not start on a Mac without it.
- The release workflow refuses a binary that links any library outside the operating system.
- Fixed a race in `behavior`: parallel render workers could share one scratch directory (macOS clock
  ticks in microseconds) and one deleted it under the other, giving a spurious render FAIL.
- Otherwise identical to rc.1 (not published: its draft release was never made public).

## 1.0.0-rc.1 — 2026-12-04

First release candidate of the Rust-only skill set. It replaces the frozen Python skills
(`openscad-cad-skills` `01c0132`).

### What is in it
- One `scad-check` binary with 56 subcommands covering every Python checker: geometry, collisions,
  motion sweep, fasteners, fits, printability, strength, metal, FEA (Gmsh + Rust solver), dynamics,
  drawings, GenKit `emit-part`, STEP import/export, rule gate, receipts and the Claude Code stop hook.
- No Python anywhere: no `.py` files, no venv, no `python3` calls in scripts, tests or CI.
- Render and verdict cache keyed on the `include`/`use` closure, `-D` values, OpenSCAD version and
  environment; files using `rands`, `import`, `text` or `surface` are never cached.
- Parallel OpenSCAD renders with time limits (OpenSCAD 600 s, Gmsh 180 s).
- Optional `--features occt`: foreign STEP surfaces (B-spline, cone, sphere, torus) read through
  OpenCASCADE and triangulated to within 0.5 % of the B-rep volume.
- Platforms: macOS arm64 and Linux x64. Windows support was removed.

### Evidence
- 261 Rust tests; 122 shell fixtures plus the 59-case GenKit suite, all green with `python3` blocked
  and `SCAD_TEST_REQUIRE_TOOLS=1`.
- Against the Python reference suite (201 fixtures): 178 match. The other 23 test Python internals
  (15), the Python FEA/dynamics stub harness (2, replaced by Rust tests and a real-Gmsh fixture) or
  Python-specific cache/slicer/STEP/tessellation plumbing (6); none is a Rust PASS where Python FAILs.

### Known limits (why this is a release candidate)
- Open false-PASS classes inherited from the reference: P62 (body fully inside another),
  P78 (seat obstruction, rotated slab), P80 (cavity vented by a hole under 3.5 mm).
- Mutation testing (`cargo mutants`) and the planted-defect benchmark have not been rerun on Rust;
  the published 35/35 and 15/15 figures were measured on the Python reference.
- FEA is linear static only; motion checking samples positions and is not a proof.
- OpenCASCADE reads run in-process without their own time limit.
