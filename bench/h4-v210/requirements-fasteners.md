# H4 v2.1.0: requirements.rs and fasteners.rs

Run: Mac mini, main `ab2ff99`, cargo-mutants 27.1.0, `h4_mutants.sh` + `h4_rerun_missed.sh`.

| File | cargo-mutants caught / missed / unviable / timeout | Killed by existing suite | Killed by new test | Equivalent | Open | Defects |
|---|---:|---:|---:|---:|---:|---:|
| requirements.rs | 30 / 36 / 6 / 0 | 33 | 0 | 3 | 0 | 0 |
| fasteners.rs | 106 / 55 / 3 / 2 | 12 | 15 | 28 | 0 | 2 |

Triage corrected on 2026-12-23 after an independent audit of the labels. Every kill below was re-run with the
mutant's diff applied to this tree. No production code was changed.

`h4_a_one_millimetre_hole_on_a_large_contact_face_is_found` is ignored as a defect: with the 400 mm square bracket over a host with a 1.2 mm hole, measured mesh sampling misses the hole and the mount check passes.
Second defect, no test yet: a hole under a small contact pad of a large part is missed for the same kind of reason (the
base samples are spread over the whole part). Both need a production change.
Both are fixed since: `covered_host_holes` was rewritten, the first test is no longer ignored, and
`h4_a_contact_plane_with_three_touching_samples_is_examined` was replaced because the gate at 1048 no longer exists.

| Mutant (ab2ff99 line:col) | Status |
|---|---|
| requirements.rs 1383:19 `NotFound` guard → `true` | equivalent (report-only): a missing lock remains unapproved/exit 2; only `UNRECORDED/WAITING` changes to `UNVERIFIED/VOID`. |
| requirements.rs 1721:13 delete `None` arm | equivalent (dead code): the following `_` arm returns the same verdict and lines for missing status. |
| requirements.rs 1799:66 `||` → `&&` | equivalent: `gate_status` and the later `weak` loop apply the same evidence-rank checks, skipping waived rows in both; evidence failure sets both conditions. |
| fasteners.rs 1017:22 `||` → `&&` | killed by new test `h4_unmatched_mount_part_does_not_index_empty_matches` (the mutant indexes `ps[0]` for an unmatched part). |
| fasteners.rs 1048:22 `<` → `==` or `<=` | killed by `h4_a_contact_plane_with_three_touching_samples_is_examined`: a plane with exactly three touching samples is skipped and the covered hole is lost. |
| fasteners.rs 1123:28 `<` → `==` or `<=` | killed by `h4_a_hole_with_three_candidate_samples_is_reported`. The operands are integer counts, so `<=` is not a float boundary. |
| fasteners.rs 1061:17 `<` → `==` | equivalent (stricter): consider smaller planes, which can add covered-hole failures only. |
| fasteners.rs 1057:31 `>` → `>=`; 1057:73 `<` → `<=`; 1061:17 `<` → `<=`; 1071:46 `>` → `>=`; 1072:56 `<` → `<=` | equivalent (boundary): include values exactly on the existing area, normal or offset edge. |
| fasteners.rs 1071:46 `>` → `==` or `<`; 1071:51 `-` → `+` or `/`; 1072:56 `<` → `==` or `>`; 1072:43 `-` → `+` or `/` | equivalent in practice: they lose or mis-filter base samples on a face that the resample at 1067 covers at least as densely. A single base sample can still lift a group from 2 to 3, so this is not a strict proof. |
| fasteners.rs 1087:49 `*` → `/` or `+` | equivalent (stricter): only the sort key changes; the dedup key at 1088 does not, so candidates can be kept but not lost. An earlier claim that a test killed `/` was wrong. |
| fasteners.rs 1110:52, 1110:66, 1110:80 `+` → `-` | equivalent (speed only): each neighbor offset iterates symmetrically from -1 through 1, so subtraction only reverses iteration order. |
| fasteners.rs 1151:33 `/` → `*` | equivalent (stricter): one ring hit becomes enough, which adds covered-hole failures only. |
| fasteners.rs 1171:69 `<` → `==` or `>` | equivalent (report-only): it suppresses later duplicate pushes while preserving the first result, so the verdict is unchanged. |
| fasteners.rs 1134:48 `>` → `>=`; 1151:44 `>` → `>=`; 1170:61 `<` → `<=`; 1171:69 `<` → `<=` | equivalent (boundary): changes only values exactly on an extent, coverage or distance edge. |
| fasteners.rs 1134:48 `>` → `==` | killed by `h4_a_covered_slot_longer_than_20_mm_is_not_reported_as_a_hole`: the mutant admits wider groups (a false FAIL). |
| fasteners.rs 1340:42 `\|\|` → `&&` | killed by `h4_mount_without_on_is_usage` (USAGE → FAIL). |
| fasteners.rs 1359:30 `&&` → `\|\|`; 1359:85 `==` → `!=` | killed by `h4_purchased_name_must_be_an_identifier`. |
| fasteners.rs 1436:29 `\|\|` → `&&` | equivalent (dead code): `fastener_numbers` already rejects a negative value. |
| fasteners.rs 1436:36 `<` → `>`; 1445:56 `<=` → `>` | killed by `h4_position_tol_with_thread_from_is_judged`. |
| fasteners.rs 1443:16 `>` → `<`; 1444:43 `\|\|` → `&&` | killed by `h4_too_small_clearance_hole_is_never_a_pass_without_thread_from`: USAGE → PASS for a screw that fails once `thread_from` is declared. |
| fasteners.rs 1499:36 `!=` → `==` | killed by new test `h4_unknown_into_material_is_inconclusive` (unsupported material otherwise reaches PASS). |
| fasteners.rs 1527:30 `&&` → `||` | killed by new test `h4_existing_positioned_stl_is_used_without_declared_instances` (empty `instances` with positioned STLs changes FAIL to Degraded). |
| fasteners.rs 1616:14 `+=` → `-=` | equivalent (stricter): any nonzero count of failed fasteners stays nonzero after wrapping subtraction, so the final failure count cannot become zero. |
