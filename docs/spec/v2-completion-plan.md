# v2.0 completion plan: from 0 to 251 verified ACs

Status 2026-12-12, main a97e3c3. Source of the ACs: `docs/VIZIJA-AC.md` (251 ACs, all `draft` and `unverified` in the
agent-bus Hub). Test links: `docs/spec/ac-test-links/`.

## 1. Where we are

Measured on Full CI run 48953710547 (all jobs green, Linux, macOS, OCCT, Windows; 1296 tests):

| Group | ACs | Linked tests pass |
|---|---|---|
| Whole AC covered by tests (`scad-rust.json`) | 103 | 103 |
| Part of the AC covered (`partial/scad-rust.json`) | 57 | 56 (AC-R63.1 needs the `manifold-rust` feature, not built in CI) |
| No test linked | 91 | – |

## 2. Steps outside the code (owner / agent-bus)

1. **Hub can run cargo tests.** agent-bus task HUB-2.9 (cargo path in `ac_verify_runner.py`) must merge. Until then
   the Hub cannot mark any scad-rust AC verified.
2. **Approve the ACs.** All 251 are `draft`. Only the owner moves them out of draft. Once 1 and 2 are done, about
   103 ACs can become verified from today's tests.

## 3. Owner decisions

### 3.1 The four ACs dropped on review (code and AC disagree)

| AC | AC says | Code today | Recommendation |
|---|---|---|---|
| R16.5 | rule marked frozen only after the purchased ISO 14253-1 text was read | the decision rule is implemented; nobody has read the paid ISO text | Either buy ISO 14253-1 and confirm, or reword: "the rule stays marked provisional until the owner confirms the ISO text was read". |
| R20.3 | unknown feature id in a requirement → UNVERIFIED, id named | unknown id is a usage error (exit 4) when the file is loaded | Reword: unknown id at load → exit 4 naming the id (catches typos, fail-closed); a feature that existed at approval and has vanished → UNVERIFIED (Codex job 128). |
| R89.1 | free cube thermal growth matches α·L·ΔT to 1e-13 | `gmsh_free_cube_validates_isotropic_and_orthotropic_thermal_growth_on_all_axes` exists; 1e-13 is below FEA round-off | Reword the tolerance (e.g. relative 1e-6) and link that test. |
| R95.2 | `.dat` without `--ccx-units`, or a reduction mismatch → exit 4 | missing units → exit 4 exists; reduction mismatch not confirmed | Keep the AC; Codex job 137 adds the missing test or code. |

### 3.2 ACs outside v2.0: proposed waiver (reason "post-v2.0 / deferred", review date 2027-03-01)

These are deliberately not in the v2.0 scope (`docs/roadmap-v2.md`, `VISION.md` "Later"/deferred):

- GPU: R32.1, R32.3 (no GPU code exists), R98.1, R98.2
- Post-v2.0 candidates: R100.1 stale evidence, R101.1 worst-case search, R102.1 QIF, R103.1 printer calibration,
  R104.1 creep, R105.1 drawing parity
- Spikes and optional work: R63.2 pure-Rust Manifold spike, R43.1, R43.2 R2 residual (optional), R77.1–R77.3 and
  R87.1, R87.2 quiddity, R85.1, R85.2 tribology crate, R99.1 published crates
- Windows support: R65.1, R65.2 (platforms are Linux and macOS; the Windows CI job is green today, so R65.1 could
  instead be linked to it)
- Needs physical parts or external material: R42.1, R42.2 (real printed parts), R30.3 (a hidden benchmark kept
  outside the repository: the owner keeps it), R91.3 (real output from a pinned slicer), R61.1, R61.3 (external
  benchmark subset)
- Later features: R70.2 (thread/gear candidates), R72.2 (ray-cast wall thickness), R75.3 (repair success rate on the
  reference projects), R76.3 (motor table), R62.2 (Manifold compile-time profile)

Decision per line: waiver, or keep and schedule.

### 3.3 Process ACs whose evidence is a script or a review, not a unit test

R6.1, R6.2, R10.1, R10.2, R38.1 (mutation campaign records), R31.2, R31.3 (CI gates and review rule), R62.1
(ci-fast time), R30.1 (reference value provenance). The Hub runner only runs test selectors. Options: the owner
marks them verified by inspection with a link to the record (`bench/H4_MUTANTS.md`, the CI workflow), or they get a
waiver "process rule, checked in review".

## 4. Code work queued (Codex)

| Job | Closes |
|---|---|
| 125–130 | vision §3 corrections (pitch bounds, approval TOCTOU, R7 absolute times, feature ID evolution, uncertainty kinds, wear source temperature); R7.1 |
| 131 | tests for ~10 ACs whose code exists (R26.3, R28.2, R29.3, R35.3, R37.2, R39.4, R76.3, R80.3, R84.2, R96.2, R31.1) |
| 132 | partial → full where the code already supports it |
| 133 | v1.9 item 11 per-variant coverage: R1.1–R1.3, R18.1, R18.2 |
| 134 | v2.0 item 15 approve a variant, `approved.json`, `approval verify`: R2.1–R2.4, R3.1, R3.2, R22.1–R22.3 |
| 135 | v2.0 item 16 loop benchmark (≥ 5 reference designs, CI job): R4.1–R4.3, R23.1, R23.2, R41.1, R41.2, R45.1, R45.2 |
| 136 | v2.0 item 18 NIST AMMT X4 end to end: R5.3, R25.1, R25.2 (needs the X4 data downloaded once, see §5) |
| 137 | process ACs as tests: no Python in the repo (2 files to port), `ab_compare.sh` exit codes, licences list, compare reduction mismatch: R31.1, R34.1, R34.2, R40.2, R95.2 |

Each job writes its tests into `docs/spec/ac-test-links/` so the Hub can verify them.

## 5. Data needed

NIST AMMT Overhang Part X4, doi:10.18434/mds2-2291 (data.nist.gov): CAD `OverhangPart_9x5x5mm.STL` (145 KB) and
one CT surface `OverhangPartX4 Part1 Surface_cleaned.zip` (210 MB), each with a published `.sha256`. Codex has no
network; the data is fetched once into `$SCAD_X4_DIR` outside the repository, and CI fetches and caches it.

## 6. v2.0 is done when

- every v2.0 release criterion R1–R7 has a passing linked test in Full CI;
- every AC is verified in the Hub, or carries an owner-approved waiver with a reason;
- `release-gate` for the release commit and Full CI on that commit are green.

## 7. Decisions taken 2026-12-12 (owner delegated: "leidžiu tau daryti pagal tavo rekomendacijas")

- §3.1: AC-R16.5, AC-R20.3 and AC-R89.1 reworded in `docs/VIZIJA-AC.md` to match the code and linked to tests
  (R20.3 partial until job 128). AC-R95.2 kept, job 137. The ISO 14253-1 text is not bought.
- §3.2: 34 ACs waived (32 on 2026-12-12, AC-R70.2 and AC-R76.3 added after job 131 found no code), listed with reasons in `docs/spec/ac-waivers.md` (review 2027-03-01). AC-R70.2 and AC-R76.3
  stay scheduled (job 131).
- §3.3: audited against the repo and CI history:
  - AC-R65.1 met: tag v1.7.0 release run 48316001415, `verify / windows` green (Clippy, tests, zip install).
  - AC-R6.1, R6.2, R10.1, R10.2, R38.1 not met (printability mutant pass 35/171, unrun timeouts, no v1.8–v2.0
    checker passes, no recorded reproduction): Codex job 138. R6 is a v2.0 release criterion.
  - AC-R31.2 not met (no clippy / release tests / shell tests on merge to main) and AC-R62.1 partly met (ci-fast
    ~15–20 min, target ~2 min): job 139.
  - AC-R30.1 not met (no provenance list for all reference values): job 140.
  - AC-R31.3 waived: "process rule, checked in review"; there is no enforcing mechanism.
- Hub: approving ACs and recording waivers are human-only in the Hub (`REFUSED HUMAN_ONLY`; no waiver API). The owner
  approves in the Hub UI (bulk approve) and copies the waivers; Claude does not.
