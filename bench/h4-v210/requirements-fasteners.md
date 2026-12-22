# H4 v2.1.0: requirements.rs and fasteners.rs

Run: Mac mini, main `ab2ff99`, cargo-mutants 27.1.0, `h4_mutants.sh` + `h4_rerun_missed.sh`.

| File | cargo-mutants caught / missed / unviable / timeout | Killed by existing suite | Killed by new test | Equivalent | Open | Defects |
|---|---:|---:|---:|---:|---:|---:|
| requirements.rs | 30 / 36 / 6 / 0 | 33 | 0 | 3 | 0 | 0 |
| fasteners.rs | 106 / 55 / 3 / 2 | 12 | 4 | 27 | 12 | 1 |

The fasteners tests were run against the mutants: `h4_unknown_into_material_is_inconclusive` killed `1499:36 !=`→`==`; `h4_unmatched_mount_part_does_not_index_empty_matches` killed `1017:22 ||`→`&&` by panicking on `ps[0]`; `h4_existing_positioned_stl_is_used_without_declared_instances` killed `1527:30 &&`→`||` by changing FAIL/exit 3 to Degraded/exit 2; and `h4_a_one_millimetre_hole_on_a_sparse_contact_face_is_found` killed `1087:49 *`→`/` by collapsing the hole candidates below the three-point group threshold. The test passed after the mutation was reverted. No production code was changed.

`h4_a_one_millimetre_hole_on_a_large_contact_face_is_found` is ignored as a defect: with the 400 mm square bracket over a host with a 1.2 mm hole, measured mesh sampling misses the hole and the mount check passes.

| Mutant (ab2ff99 line:col) | Status |
|---|---|
| requirements.rs 1383:19 `NotFound` guard → `true` | equivalent (report-only): a missing lock remains unapproved/exit 2; only `UNRECORDED/WAITING` changes to `UNVERIFIED/VOID`. |
| requirements.rs 1721:13 delete `None` arm | equivalent (dead code): the following `_` arm returns the same verdict and lines for missing status. |
| requirements.rs 1799:66 `||` → `&&` | equivalent: `gate_status` and the later `weak` loop apply the same evidence-rank checks, skipping waived rows in both; evidence failure sets both conditions. |
| fasteners.rs 1017:22 `||` → `&&` | killed by new test `h4_unmatched_mount_part_does_not_index_empty_matches` (the mutant indexes `ps[0]` for an unmatched part). |
| fasteners.rs 1048:22 `<` → `==`; 1123:28 `<` → `==` | open: groups with exactly three samples are skipped, which can hide a covered host hole. |
| fasteners.rs 1061:17 `<` → `==` | equivalent (stricter): consider smaller planes, which can add covered-hole failures only. |
| fasteners.rs 1048:22 `<` → `<=`; 1057:31 `>` → `>=`; 1057:73 `<` → `<=`; 1061:17 `<` → `<=`; 1071:46 `>` → `>=`; 1072:56 `<` → `<=` | equivalent (boundary): include samples exactly on the existing count, area, normal or offset edge. |
| fasteners.rs 1071:46 `>` → `==` or `<`; 1071:51 `-` → `+` or `/`; 1072:56 `<` → `==` or `>`; 1072:43 `-` → `+` or `/` | open: can discard ordinary coplanar samples and hide a covered host hole. |
| fasteners.rs 1087:49 `*` → `/` | killed by new test `h4_a_one_millimetre_hole_on_a_sparse_contact_face_is_found`; the mutant collapses candidates so the covered hole is missed. |
| fasteners.rs 1087:49 `*` → `+` | open: changes candidate quantization and may merge distinct sub-millimetre holes. |
| fasteners.rs 1110:52, 1110:66, 1110:80 `+` → `-` | equivalent (speed only): each neighbor offset iterates symmetrically from -1 through 1, so subtraction only reverses iteration order. |
| fasteners.rs 1151:33 `/` → `*` | equivalent (stricter): requiring more ring hits can add covered-hole failures only. |
| fasteners.rs 1171:69 `<` → `==` or `>` | equivalent (report-only): it suppresses later duplicate pushes while preserving the first result, so the verdict is unchanged. |
| fasteners.rs 1123:28 `<` → `<=`; 1134:48 `>` → `>=`; 1151:44 `>` → `>=`; 1170:61 `<` → `<=`; 1171:69 `<` → `<=` | equivalent (boundary): changes only values exactly on sample-count, extent, coverage or distance edges. |
| fasteners.rs 1134:48 `>` → `==` | open: may discard valid hole groups. |
| fasteners.rs 1340:42 `||` → `&&`; 1359:30 `&&` → `||`; 1359:85 `==` → `!=` | equivalent (usage-only): changes mount-field or purchased-name input validation only. |
| fasteners.rs 1436:29 `||` → `&&`; 1436:36 `<` → `>`; 1443:16 `>` → `<`; 1444:43 `||` → `&&`; 1445:56 `<=` → `>` | equivalent (usage-only): changes `position_tol` / `thread_from` input validation only. |
| fasteners.rs 1499:36 `!=` → `==` | killed by new test `h4_unknown_into_material_is_inconclusive` (unsupported material otherwise reaches PASS). |
| fasteners.rs 1527:30 `&&` → `||` | killed by new test `h4_existing_positioned_stl_is_used_without_declared_instances` (empty `instances` with positioned STLs changes FAIL to Degraded). |
| fasteners.rs 1616:14 `+=` → `-=` | equivalent (stricter): any nonzero count of failed fasteners stays nonzero after wrapping subtraction, so the final failure count cannot become zero. |

STATUS: INCOMPLETE — 12 verdict/exit-changing mutants remain open, including the small-face three-sample cases for 1048:22 and 1123:28 and covered-hole candidate-filter mutants; one covered-hole sampling defect remains ignored. The requested branch rename was not performed because this worktree forbids writes to `.git`.
