# AC waivers for v2.0

Decided 2026-12-12 by Claude under the owner's delegation ("leidžiu tau daryti pagal tavo rekomendacijas") on
`docs/spec/v2-completion-plan.md` §3.2. A waiver is not verification: these ACs stay UNVERIFIED and are out of the
v2.0 release scope. Review date for every line: 2027-03-01. The agent-bus Hub has no waiver API yet, so this file is
the record; whoever has Hub access copies each line into the Hub as a waiver on the AC's current revision.

| AC | Reason |
|---|---|
| AC-R32.1, AC-R32.3 | GPU: no GPU code exists; deferred (VISION "Later"). |
| AC-R98.1, AC-R98.2 | GPU backend `scad-compute`: deferred, needs R32 profile first. |
| AC-R100.1 | Stale `approved.json` on any verdict-cache input change: post-v2.0 candidate (v2.0 job 134 covers `approval verify`). |
| AC-R101.1 | Worst-case tolerance search: post-v2.0 candidate. |
| AC-R102.1 | QIF (ISO 23952) export: post-v2.0 candidate. |
| AC-R103.1 | Printer/material calibration profiles: post-v2.0 candidate. |
| AC-R104.1 | Creep with cited data: post-v2.0 candidate. |
| AC-R105.1 | Remaining drawing parity cases: post-v2.0 candidate. |
| AC-R63.2 | Pure-Rust Manifold spike: optional spike, not v2.0. |
| AC-R43.1, AC-R43.2 | R2 mutant residual: optional work. |
| AC-R77.1, AC-R77.2, AC-R77.3, AC-R87.1, AC-R87.2 | quiddity spike: optional, no dependency added. |
| AC-R85.1, AC-R85.2 | Tribology crate: deferred. |
| AC-R99.1 | Publishing crates: deferred. |
| AC-R65.2 | Windows installer behaviour: supported platforms for v2.0 are Linux and macOS. |
| AC-R42.1, AC-R42.2 | Need real printed parts; owner's physical work. |
| AC-R30.3 | Hidden benchmark kept outside the repository; owner keeps and runs it. |
| AC-R91.3 | Needs real output from a pinned slicer. |
| AC-R61.1, AC-R61.3 | External benchmark subset: deferred. |
| AC-R70.2 | Thread/gear candidates in `discover-features`: later feature; job 131 found no code (ignored gap test). |
| AC-R72.2 | Ray-cast wall thickness: later feature. |
| AC-R28.2 (printability wall thickness only) | Face-ray wall thickness has no proven sampling bound (sqrt(area/rays) gives ~5 mm on a flat 2 mm plate), so it keeps its sampled PASS/FAIL and records the empirical spacing; every other sampled check is covered. Decided 2026-12-16. |
| AC-R76.3 | Motor table with reliability tags: later feature; job 131 found no code (ignored gap test). |
| AC-R75.3 | Repair success rate on the reference projects: later feature. |
| AC-R62.2 | Manifold compile-time profile: later. |
| AC-R31.3 | Process rule, checked in review; no enforcing mechanism. |

Not waived, still scheduled: AC-R95.2 (job 137), AC-R31.1 (job 137 ports the 2 Python files), AC-R28.2 and AC-R35.3
(job 141), AC-R65.1 (met by the Windows release job, see §7 of the plan).
