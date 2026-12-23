# H4: mutants that could turn a FAIL into a PASS

Measured 2026-12-05 on `agent/bundle-a` (base 138c3f0 plus the H5 commit) with cargo-mutants
27.1.0, one file at a time (`--file crates/scad-checks/src/<file>.rs`). Line:column positions
are those of that tree; later commits move the lines.

## How a survivor was judged

1. **cargo-mutants** runs only the Rust tests. Its `missed` mutants were then re-run in a private
   copy of the worktree against the scad-checks lib tests, `prop_inputs`, `metamorphic` and the
   checker's shell fixtures (which cargo-mutants does not run). A mutant any of these fails is
   **killed by the existing suite**.
2. A mutant that survived that and can make a FAIL verdict PASS got a new test. The test is
   shown failing on that mutant (single-mutant run).
3. The rest are **equivalent** for the verdict, with the reason below:
   *boundary* (differs only at an exact float equality), *stricter* (can only add failures),
   *report-only* (changes a NOTE/WARN/count line, never the verdict), *speed only* (skips a
   shortcut and computes exactly), *usage-only* (input validation: USAGE vs accepted, no FAIL
   involved), or *dead code*.
4. **Open**: neither killed nor shown equivalent.

## Summary

| File | cargo-mutants caught / missed / unviable / timeout | Killed by existing suite | Killed by new test | Equivalent | Open |
|---|---|---|---|---|---|
| check_limits.rs | 33 / 56 / 4 / 0 | 34 | 7 | 15 | 0 |
| collisions.rs | 106 / 82 / 10 / 0 | 24 | 17 (11 in pass 2, 4 after it, 2 on 2026-12-10) | 41 | 0 |
| fasteners.rs | 120 / 109 / 3 / 2 | 2 of 4 re-run | see table | see table | rest not re-run |
| fasteners.rs, covered_host_holes + run_with_assets (2026-12-05, main 3944f6b) | 41 / 23 / 0 / 0 of 64 tested (158 in scope; stopped) | not re-run | 5 | 8 | 10 triaged none; 94 not tested |
| fasteners.rs, covered_host_holes + run_with_assets, full (2026-12-10, main 49cf279) | 109 / 61 / 3 / 2 | 14 | 7 | 40 | 0 |
| motion_sweep.rs | 47 / 152 / 4 / 0 | 51 of 71 re-run | 5 | 15 | 81 not re-run / not triaged |
| motion_sweep.rs, evaluate + run_one + run (2026-12-10, main 1eae890) | 108 / 126 / 8 / 1 | 28 | 31 | 67 | 0 |
| printability.rs | run stopped at 35 / 171 (6 / 21 / 0 / 0 at the last full read) | 0 | 3 | 18 | rest not run |
| requirements.rs, campaign 2026-12-13 (a412d45; triaged on main e4cfae7) | 16 / 46 / 6 / 0 | 31 (scad-check requirements_cli) | 12 | 2 | 0 (1 report-only: 1231:19) |
| wear.rs, campaign 2026-12-13 (a412d45; triaged on main e4cfae7) | 95 / 37 / 11 / 0 | 0 | 20 | 17 | 0 |
| printability.rs, campaign 2026-12-13 (a412d45; triaged on main e4cfae7) | 42 / 69 / 1 / 0 | 0 | 4 | 65 | 0 |
| metrology/fit.rs, campaign 2026-12-13 (a412d45; triaged on main 61f85ba) | 63 / 10 / 1 / 0 | 0 | 9 | 1 | 0 |
| metrology/conformance.rs, campaign 2026-12-13 (a412d45; triaged on main 61f85ba) | 144 / 37 / 1 / 0 | 0 (6 also by a test added after a412d45) | 32 | 5 | 0 |
| metrology/deviation.rs, campaign 2026-12-13 (a412d45; triaged on main 61f85ba) | 71 / 34 / 1 / 0 | 0 | 23 | 11 | 0 |
| metrology/flatness.rs, campaign 2026-12-13 (a412d45; triaged on main 61f85ba) | 35 / 21 / 1 / 0 | 0 | 9 | 12 | 0 |
| metrology/icp.rs, campaign 2026-12-13 (a412d45; triaged on main be7ba8e; 172:65 caught 2026-12-15, `m158-icp172`) | 45 / 25 / 4 / 0 | 0 | 18 | 5; 2 report-only (216:63, 2026-12-15) | 0 |
| metrology/scan.rs, campaign part 2 (50535cad; current tree) | 172 / 10 / 12 / 0 | 141 | 31 | 10 | 0 |
| feature_discovery.rs, campaign part 2 (50535cad; current tree) | original: 287 / 173 / 2 / 2; survivor re-run: 39 / 134 / 0 / 0; round 2: 38 / 94 / 0 / 0; round 3: 2 / 92 / 0 / 0; round 4: 82 / 9 / 0 / 0; 379 rerun (`m158-fd379`): 4 / 1 / 0 / 0 | 0 | 138 | 2 + 33 (8 equivalent, 25 boundary) | 0 |
| cmd/variants.rs, campaign part 2 (50535cad; current main) | campaign: 109 / 68 / 2 / 0; survivor re-run: 43 / 25 / 0 / 0; 2026-12-15: 601:17 caught | 0 | 44 | 6 equivalent, 14 report-only, 4 not FAIL→PASS | 0 |
| [requirements.rs](h4-v210/requirements-fasteners.md), v2.1.0 (main ab2ff99) | 30 / 36 / 6 / 0 | 33 | 0 | 3 | 0 |
| [fasteners.rs](h4-v210/requirements-fasteners.md), v2.1.0 (main ab2ff99) | 106 / 55 / 3 / 2 | 12 | 15 | 28 | 0 |
| [motion_sweep.rs](h4-v210/motion-sweep.md), v2.1.0 (main ab2ff99) | 183 / 80 / 8 / 0 | 18 | 17 | 45 | 0 |
| [printability.rs](h4-v210/printability.md), v2.1.0 (main ab2ff99) | 47 / 64 / 1 / 0 | 0 | 1 | 63 | 0 |
| [wear.rs](h4-v210/wear-metrology.md), v2.1.0 (main ab2ff99) | 115 / 20 / 11 / 0 | 2 | 3 | 15 | 0 |
| [metrology/icp.rs](h4-v210/wear-metrology.md), v2.1.0 (main ab2ff99) | 63 / 7 / 4 / 0 | 0 | 0 | 7 | 0 |
| [metrology/flatness.rs](h4-v210/wear-metrology.md), v2.1.0 (main ab2ff99) | 47 / 11 / 1 / 0 | 0 | 0 | 11 | 0 |

The fasteners, motion_sweep and printability passes did not finish: the session's scratch area
(mutant outputs and kill logs) was wiped by a restart before the last results were read. What is
listed below is what was measured before that. The "not re-run" mutants are not claimed either
way.

## check_limits.rs

New tests: `removing_an_approved_opt_out_passes`, `scad_declared_limits_fail_when_loosened`,
`press_fit_axis_is_locked_for_a_typed_case`, `explicit_load_case_default_matches_the_implicit_one`,
`new_limit_looser_than_its_approved_default_fails_and_a_tighter_one_passes`.

| Mutant | Status |
|---|---|
| 328:39 `==`→`!=` in inventory | killed by new test (explicit default load case) |
| 360:51 `==`→`!=`, 361:13 `\|\|`→`&&` in inventory | killed by new test (press-fit axis) |
| 592:30, 611:31 `==`→`!=` in inventory | killed by new test (`$fs`/`$fn`, MARGIN_EXCLUDES_OK argument) |
| 652:5 default_for → `Some(1.0)`; 665:9, 666:9 `\|\|`→`&&` | killed by new test (new limit looser than its default; volume/mass tolerance) |
| 773:20 `==`→`!=` in check | stricter: every removed key still fails; only a removed opt-out flag differs, and the mutant fails it. (`removing_an_approved_opt_out_passes` was meant to kill it and does not: its project removes no locked flag.) |
| 121:13 `&&`→`\|\|` in put | report-only: OPEN QUESTION detection; questions are printed and never change the verdict |
| 257:21 `&&`→`\|\|` in inventory | equivalent: an empty or non-object behavior.json also records clearance.default; an extra inventory key only adds a comparison |
| 386:24 `>`→`>=` in inventory | equivalent: differs only for a zero force vector, whose magnitude stays locked as force_N (min) |
| 749:15 `<`→`<=` in check | report-only: adds the "approved before schema" OPEN QUESTION line |
| 789:32 `>`→`>=`, 789:69 `<`→`<=`, 810:37 `>`→`>=`, 810:75 `<`→`<=` | boundary, stricter: fails a value exactly at the approved one ±1e-9; never passes a looser one |
| 797:21, 797:27, 797:34 | report-only: which keys get a "NOTE: tightened" line |
| 824:26, 824:51, 824:58 | report-only: the "N new (unlocked)" count in the summary line |

## collisions.rs

New tests: `declared_contact_region_rules_each_fail_and_pass_on_their_own_geometry`,
`compact_rotated_overlap_reports_its_least_thickness`, the rotated blocks in
`piece_depth_measures_true_thickness_of_a_tilted_slab`,
`declared_press_fit_that_does_not_touch_is_missing_interference`,
`open_part_is_degraded_apart_and_fails_when_it_overlaps`.

| Mutant | Status |
|---|---|
| 253:53 `>`→`<` in piece_depth | killed by new test (rotated 3×5×8 block) |
| 11 mutants in pass 2, among them 311 (×2), 319 `&&`→`\|\|` and delete `!`, 322 `<`→`>`, 440 | killed by new test (region rules) |
| 696:23 `>`→`<`, 696:32 delete `!` | killed by new test (press fit that does not touch) |
| 862:17 `\|\|`→`&&` in run_with_assets | killed by new test (open part DEGRADED) |
| 253:53 `>`→`>=` | boundary: face grouping at dot exactly 0.99 |
| 253:53 `>`→`==` | killed by new test `h4_non_convex_piece_depth_is_the_deepest_ray_of_each_coplanar_group` (2026-12-10; depth 2.0 instead of 8.0) |
| 273:17 `<`→`<=` | boundary: group area exactly 10 % of the largest |
| 273:17 `<`→`==` | killed by the same test (2026-12-10; the tilted 1 mm cube groups pass the area cut, depth 1.0 instead of 8.0) |
| 294:31 `>`→`>=` | boundary: ray hit at exactly 1e-4 mm |
| 299:22 `>`→`>=` | equivalent: every inward ray from a closed piece hits its far side; pieces under 1e-6 mm³ or 0.01 mm are dropped first |
| 319:56 `>=`→`<` | equivalent for the verdict: drops small instead of large non-volume pieces; watertight intersections are closed volumes, an open part makes the run DEGRADED first |
| 322:25 `<`→`==` / `<=` | stricter (sub-floor slivers become extra regions) / boundary 0.5 mm³ |
| 369:54 `<`→`<=` | boundary: thickness exactly 0.01 mm |
| 381:32 `>`→`>=` / `==` | killed by `tilted_corner_contact_depth_exceeds_declared_window`: contact depth is measured by the collision query; geometric intersection depth is not an upper bound (the tilted case is 1.0 mm vs 0.808 mm) |
| 394:25 `>`→`>=` | stricter: a zero-volume part is never swallowed |
| 488:67 `>`→`==` / `>=` | equivalent: far-pair skip; a far pair measured anyway is above every tolerance |
| 521:60 `>`→`>=` / 522:55 `>`→`>=` | boundary: depth 1e-8 / volume 1e-6 |
| 521:60 `>`→`==` | equivalent: a working boolean still flags the volume; without one the pair fails as CANDIDATE TOUCH (new open-part test) |
| 529:58 `!=`→`==` | report-only: wording of the overlap-volume suffix |
| 547:30 `<`→`<=`, 547:44 `>`→`>=` | boundary, stricter: window edges |
| 623:31 `>`→`>=` | stricter or equal: zero-width window already failed any depth |
| 633:43, 633:59 `>`→`>=` | boundary, stricter: 25 % rule at equality |
| 660, 666, 678, 679 (14 mutants) | dead code: the volume-only fallback after `if let Some(depth)`; bounded_depth_geometry always returns Some when the intersection exists |
| 708:48, 708:55 | report-only: sign of a printed 0.000 gap |
| 714:47 `>`→`>=` | equivalent: distances are never negative here |

## fasteners.rs

New tests: `screw_rules_each_fail_on_their_defect_and_pass_when_fixed` (position_tol F+T and
F+2T, bottoming out, head seat, empty space, insert length, aluminium engagement),
`nut_dimensions_reject_negative_or_flat_nuts_and_empty_nut_part`, a zero-count case in
`mount_count_uses_half_diameter_plus_clearance_margin`, and an `errors.is_empty()` assertion for
a modeled nut checked against itself.

The kill pass reached 4 of 109 survivors before it was stopped for these tests: 154:5 (inside →
`vec![]`) and 228:12 (delete `!`) are killed by the fixtures `fasteners_head_cross_fail` and
`fasteners_mount_covers_host_hole_fail`.

Single-mutant runs, each failing a new test: 260:12 `>`→`==` (no position_tol check), 261 `\|\|`→`&&` (a screw into a part checked as a free bolt), 262 `!=`→`==` (a free bolt with thread_from 0 skips the check), 283 `>`→`==` and 289 `<`→`>` (bottoming out unreported), 319 `&&`→`\|\|`, 325 delete `!`, 352 `<`→`>` (insert length), 363 `<`→`>` (aluminium engagement), 414 `!=`→`==` (modeled nut checked against itself), 554 `<`→`==` (negative nut_at accepted), 570 delete `!` (empty nut_part accepted), 651 mount_count → `Some(1)`. The sibling operators on the same lines (for example 260 `<`, 283 `<`, 289 `==`, 352 `==`/`>`, 363 `==`/`>`, 554:28 and 554:44 `\|\|`→`&&`, 570:39) fail the same assertions but were not run one by one.

| Mutant | Status |
|---|---|
| 260:12 `>`→`>=` | equivalent: position_tol 0 repeats the shank check at r = d/2 |
| 262:28 `\|\|`→`&&` | stricter: checks a longer span |
| 283:18 `>`→`>=` | equivalent for the verdict: "bottoms out" instead of "no pilot", both FAIL |
| 289:43 `<`→`<=`, 352:27 `<`→`<=`, 363:38 `<`→`<=`, 372:23, 425:23, 465:17, 611:24, 639:20 | boundary |
| 306 (all) | report-only: tapped-hole WARN line |
| 357:9, 359:58 | stricter: the engagement rule runs in more cases |
| 365 (all) | report-only: plastic engagement is a WARN |
| 443:46 | stricter: only an axis along X changes; the ring is then NaN and the nut has no seat (FAIL) |
| 563:27, 563:45 | equivalent: `fastener_numbers` runs first and rejects non-finite values (audit 6, 2026-12-11; the earlier reason "JSON cannot hold non-finite" was not checked) |
| 617:10, 620:17 | equivalent: at t exactly 0 or 1 the recomputed s is the same optimum |
| covered_host_holes (722–873, 25 mutants), run_with_assets (1065–1363, 32 mutants) | not re-run: the pass for them was lost in the restart. The run_with_assets mutants at 1065–1311 are input validation (USAGE vs accepted); 1363 is the verdict and is covered by the fasteners pass/fail fixtures, but that was not re-measured here |

### fasteners.rs, second pass (2026-12-05)

Run on the Linux runner on Pro (`scripts/linux-runner/run.sh pro 3944f6b -- ...`) with
`cargo mutants --in-place --profile release -f crates/scad-checks/src/fasteners.rs
-F "(in |replace )(covered_host_holes|run_with_assets)\b" -- -- --skip printability::`.
`--in-place` is needed: scad-checks `include_str!`s `scad-modeler/schema`, outside the copied
workspace. The printability lib tests are skipped (about 400 s per mutant on Pro, unrelated to
this file). Line numbers are those of 3944f6b. The round was stopped after 64 of 158 mutants
(about 1.7 min per mutant on Pro); the shell fixtures were not re-run for the survivors.

New tests: `a_small_host_hole_under_a_large_plate_is_still_found`,
`a_raised_step_beside_a_covered_hole_does_not_hide_it` (each shown failing on its mutants by a
single-mutant run).

| Mutant | Status |
|---|---|
| 750:12 delete `!` (planes taken from non-touching samples) | killed by new test (small hole) |
| 777:41 `*`→`+`, `*`→`/` (extra sample count) | killed by new tests (too few samples over a 2 mm hole) |
| 782:17 `&&`→`\|\|` (touching samples become candidates) | killed by new test (small hole): the hole merges into the whole contact face; the 16 mm bracket hid this because its face is under the 20 mm limit |
| 769:44 `&&`→`\|\|` (faces outside the contact plane sampled) | killed by new test (raised step) |
| 729:22 `\|\|`→`&&` | stricter: only reached with one or several matching parts (mount_count already found one); several parts get checked instead of skipped |
| 760:22 `<`→`<=`, `<`→`==` | boundary: a contact plane with exactly 3 touching samples (`==` also checks planes with 1–2: stricter) |
| 769:31 `>`→`>=`, 769:73 `<`→`<=`, 781:46 `>`→`>=` | boundary: normal or offset exactly at its tolerance |
| 773:17 `<`→`<=`, `<`→`==` | boundary: plane area exactly 1 mm² (`==` also checks smaller planes: stricter) |
| 783:20 delete `!`, 792:16 delete `!`, 796:49 `*`→`+`/`/`, 797:50 `*`→`+`/`/`, 819:52/66/80 `+`→`-`, 819:80 `+`→`*` | **open**: survived the Rust tests, not triaged |
| covered_host_holes after 819 and run_with_assets (94 mutants) | not tested in this pass |

The open and untested rows above are superseded by the third pass below.

### fasteners.rs, third pass (2026-12-10)

Mac mini, main 49cf279, line numbers of that tree; every mutant of covered_host_holes and run_with_assets (175):
109 caught, 61 missed, 3 unviable, 2 timeouts. Reproduce:

```bash
H4_OUT=<dir> CARGO_TARGET_DIR=<dir> bench/h4_mutants.sh fasteners "covered_host_holes|run_with_assets"
CARGO_TARGET_DIR=<dir> bench/h4_rerun_missed.sh <dir>/mutants.out "*fasteners*" \
  "binary(prop_inputs) | binary(metamorphic) | binary(validate_cli) | binary(upstream_diagnostics_cli)"
```

14 of the 61 were killed by the fixtures (fasteners_purchased 8, fasteners_mount_covers_host_hole_fail 2,
p27_fasteners 2, fasteners_mount 1) and the Rust tests (1). New tests, each re-run against the survivors:
`h4_unknown_tool_drive_on_an_otherwise_passing_screw_is_inconclusive`, `h4_a_mount_naming_no_positioned_part_fails`,
`h4_no_fasteners_is_never_a_pass`, `h4_a_hole_just_off_a_coordinate_plane_is_found`, `h4_a_one_millimetre_hole_is_found`.

| Mutant | Status |
|---|---|
| 1103:92 `<=`→`>` | killed by new test (hole points no longer join into one group) |
| 1124:39 `-`→`/` | killed by new test (a hole spanning x 0.05..4.05 was dropped by a coordinate ratio) |
| 1524:25 `\|\|`→`&&` | killed by new test (no fasteners passed instead of "nothing checked") |
| 1640:31 `+=`→`-=`/`*=`, 1710:29 `>`→`<` | killed by new test (unknown tool drive on a passing screw became PASS) |
| 1664:18 `+=`→`*=` | killed by new test (a mount naming no STL passed) |
| 1010:22 `\|\|`→`&&` | stricter or a crash: checks the first of several matching parts instead of none; no part panics, never PASS |
| 1041:22 (2), 1054:17 (2), 1113:28 (2) | boundary: exactly 3 samples, 1 mm² of plane, 3 points in a group (`==` also checks smaller ones: stricter) |
| 1050:31, 1050:73, 1062:46, 1063:56, 1141:44, 1160:61 | boundary: normal, offset, ring fraction or covered_ok distance exactly at its tolerance |
| 1077:49 (2), 1078:50 `*`→`+` | killed by `submillimetre_hole_samples_remain_distinct_under_large_plate`; coarser de-duplication merges the samples needed to detect a 0.6 mm radius hole |
| 1100:52/66/80 `+`→`-` | equivalent: `cell - d` over d in -1..=1 visits the same 27 cells (audit 6 confirmed) |
| 1100:80 `+`→`*` | killed by `hole_in_vertical_contact_face_of_narrow_host_is_found`; multiplying the z cell loses neighboring cells for the vertical contact face |
| 1124:48 `>`→`==`/`>=` | stricter (groups over 20 mm are also checked) or boundary (exactly 20 mm) |
| 1141:33 `/`→`*` | stricter: any ring hit counts as surrounded |
| 1161:69 (3) | report-only: changes how many nearby hole centres are listed; the first is always listed, so the mount still fails |
| 1321:42, 1340 (2), 1417 (2), 1424:16, 1425:43, 1426:56, 1480:36 | usage-only: mount, purchased-name, position_tol and into_material validation |
| 1508:30 `&&`→`\|\|` | stricter: also renders instances when STLs are given |
| 1597:14 `+=`→`-=` | equivalent: `nbad` has a single write site and cannot wrap back to 0 (audit 6) |
| 1664:18, 1668:18, 1678:22 `+=`→`-=` | the counter is now a per-mount bool list, so these mutants no longer exist; regression tests `covered_hole_mount_failure_is_not_lost_after_an_earlier_mount`, `too_few_fasteners_marks_mount_record_failed`, and `missing_part_and_covered_hole_mounts_both_fail`; audit 6 reproduced FAIL→PASS with the old counter |

Not covered: the 2 timeout mutants were not re-run; 1100:80 is reasoned, not measured.

## motion_sweep.rs

New test: `declared_allowance_belongs_to_its_own_pair_and_odd_drivers_get_no_shortcut`.

| Mutant | Status |
|---|---|
| 452:17 / 452:39 `&&`→`\|\|` in declared | killed by new test (an allowance declared for a/b leaked to a/c and b/c) |
| 456:5 allowed_depth → 1.0 | killed by new test |
| 670:30 `\|\|`→`&&` in sign_failures | killed by new test (gear mesh with one ratio 0) |
| 688:25 `\|\|`→`&&` in periodicity | killed by new test (prismatic driver gets no period shortcut) |
| 102 (3 mutants) | usage-only: profile_shift "auto" validation |
| 510:5, 510:39 | equivalent: AABB prefilter; a wider prefilter only measures more pairs exactly |
| 514:5 (3 constant bounds) | equivalent: equal constant boxes always overlap, so every pair is measured |
| 586:22 `>`→`>=` | boundary: overlap volume exactly 1e-8 |
| 591:36 (3 mutants) | killed by `tilted_corner_contact_depth_exceeds_declared_window`: a tilted corner's 1.0 mm contact depth exceeds the 0.808 mm geometric depth |
| 672:31, 672:45 | equivalent: differ only for a zero ratio, which line 670 reports |
| 699:9 `<`→`<=` | boundary: period mismatch exactly 1e-6 |
| 714 onwards (evaluate, run_one, run; 116 mutants) | superseded by the second pass below |

### motion_sweep.rs, second pass (2026-12-10)

Mac mini, main 1eae890, line numbers of that tree. Reproduce:

```bash
H4_OUT=<dir> CARGO_TARGET_DIR=<dir> bench/h4_mutants.sh motion_sweep "evaluate|run_one|run"
CARGO_TARGET_DIR=<dir> bench/h4_rerun_missed.sh <dir>/mutants.out "*motion*" \
  "binary(prop_inputs) | binary(metamorphic) | binary(validate_cli) | binary(fail_hint_wording_cli)"
```

`h4_rerun_missed.sh` first runs the same tests and fixtures on the unmutated tree and stops if they fail (a
first version passed `-q` to nextest, which rejects it, and reported every survivor as killed; see
I-1523). 243 mutants, 3 h: 108 caught, 126 missed, 8 unviable, 1 timeout. Of the 126, 28 were killed by
the CLI tests and fixtures (motion_period_shortcut_clearance 10, motion_groups 5, motion_sweep_input_validation
4, p27_motion 2, motion_groups_unassigned_fail 1, Rust tests 6).

New tests (each re-run against the survivors, the kills re-checked one mutant at a time on a clean tree):
`h4_worst_pair_is_the_smallest_margin_not_the_smallest_distance`, `h4_a_stop_must_be_met_past_the_declared_end_not_the_other_one`,
`h4_the_low_stop_is_probed_below_the_range_not_inside_it`, `h4_a_range_that_does_not_start_at_zero_is_swept_end_to_end`,
`h4_gear_period_shortcut_sweeps_one_whole_period`, `h4_sampled_pair_is_swept_across_a_range_below_zero`,
`h4_sampled_declared_contact_still_owes_its_clearance`, `h4_samples_reach_the_high_end_when_the_closest_approach_is_at_the_low_end`
(scad-checks), `unavailable_gear_dist_keeps_motion_sweep_degraded` (scad-check `h4_motion_cli`).

| Mutant | Status |
|---|---|
| 1806:29 `-`→`+`, 1819:23 `-`→`+` | killed by new test (the violating pair stops being the worst one) |
| 1951:30, 1952:22, 1953:16, 1954:30 `>`→`<` | killed by the new stop tests (stops validation accepts bad input that then probes wrongly) |
| 1977:27 `-`→`+`, 1980:56 `-`→`+`/`/` | killed by new tests (sampled-only pair over [-90, 90]; samples stop short of the high end) |
| 1995:47 `-`→`+` | killed by new test |
| 2032:38 `+`→`*` | killed by new test (the period sweep shrank to t = lo) |
| 2040:23 `<`→`==`, `>` | killed by new test |
| 2166:55 `\|\|`→`&&`, 2166:77 `>`→`==`/`<` | killed by new test (a sampled declared contact with a clearance requirement) |
| 2176:37, 2178:47, 2182 (8), 2184:20, 2184:39 | killed by the new stop tests |
| 2453:14 `\|=`→`&=` | killed by new CLI test (DEGRADED gear axis check became PASS) |
| 2472:39 `==`→`!=` | killed by new test (the motion record said PASS on a failing sweep) |
| 2540:13 delete json | killed by new test (records missing on FAIL) |
| 1798:31, 1799:27 `>`→`>=` | boundary: own volume exactly 0, overlap exactly at the fraction |
| 1801 (4) | report-only: the overlap percentage in the FAIL line; the swallowed list decides |
| 1806:29 `-`→`/` | killed by `clearance_violation_is_reported_after_pair_at_exact_requirement` (expected; mutant not re-run) |
| 1807:22, 1820:18 `<`→`<=` | boundary: equal margins, both or neither violate |
| 1814:25 delete `-` | report-only: the clash list decides; worst only names and centres refinement on a sample that already clashed |
| 1921:11 `>`→`>=` | equivalent: swapping equal ends |
| 1933:21, 1934:36, 1950:17, 1952:12, 1953:13, 1954 (5) | killed by `absurd_step_count_is_usage_error` and `stop_probe_count_over_limit_is_usage_error`; invalid sweep and stop counts must return USAGE before sampling (expected; mutant not re-run) |
| 1977:57 `+`→`*`, 1990:24, 1992:34, 1993:16 | killed by `refinement_finds_clash_between_coarse_samples` and `declared_step_samples_the_grid_point_after_refinement` |
| 2008:43, 2012:21 | conservative: only picks the symmetry tolerance; the deviation bound at 2040 still has to hold |
| 2018 (4), 2035 (3), 2038 (2), 2040:23 `<=`, 2040:52 `<=` | equivalent: a period shortcut needs revolute drivers with teeth, so its pairs are continuous and the parts symmetric to 1e-10 mm; the swept period then holds every pose and the bound only decides at that scale. A shortcut past the range (2018) sweeps more, never less |
| 2046 (2) | report-only: `hi` is only reported after this line |
| 2071, 2074, 2089, 2090 (6) | killed by `declared_resting_contact_sliding_in_plane_falls_back_to_sampling_not_inconclusive` and `concrete_collision_keeps_fail_precedence_over_an_unresolved_pair`; these mutants overstate the evidence text (expected; mutant not re-run) |
| 2109 (2), 2115:63 | equivalent: the advancement sample is pushed into the results, where the violation filter finds it; 2115 only de-duplicates a FAIL line |
| 2132:25, 2135:22 | report-only |
| 2165:25, 2165:46 | boundary: within 2e-12 mm of the requirement |
| 2166:77 `>`→`>=` | equivalent: an allowed pair with required 0 has worst 0, never below -1e-12 |
| 2179 (2), 2184:34 | killed by `stop_probes_detect_thin_plate_between_nominal_steps`; stop detection should find a 0.3 mm plate between nominal probes, so probe spacing is capped at the detection length (expected; mutant not re-run) |
| 2229 (5) | report-only: the clearance value in the JSON |
| 2234:28, 2237:12, 2238 (2) | change FAIL to DEGRADED; killed by `concrete_collision_keeps_fail_precedence_over_an_unresolved_pair` (expected; mutant not re-run) |
| 2555:13 delete json | never PASS: records dropped on a DEGRADED result leave coverage UNVERIFIED |

Not covered: the shell fixtures were run only for the 126 survivors of this pass, not for the earlier pass;
the timeout mutant (1977:57 `+`→`-`) was not re-run.

## printability.rs

cargo-mutants needed `profile.dev.opt-level=3` (the dev-profile baseline timed out on the drain
tests). The run was lost at 35 of 171 mutants.

New assertions in `restricted_drain_detects_unreachable_core_and_accepts_open_convex_volume`:
an inside-out (negative volume) hollow is not convex, an inside-out cube is.

| Mutant | Status |
|---|---|
| 603:66 `<`→`==` / `>`, 603:84 `<`→`==` in is_convex | killed by new test (the convex shortcut skips the drain grid, so a false "convex" would PASS a trapped cavity) |
| 586:5 → false, 587:15, 587:78 (3), 603:30, 603:42 (2), 603:72, 603:84 `>` | speed only: never convex, the full drain grid runs |
| 587:22 `\|\|`→`&&` | killed by `zero_net_volume_mesh_is_not_convex` |
| 603:24 `>`→`>=`, 603:66 `<`→`<=` | equivalent: volume exactly 0 already returned false |
| 603:84 `<`→`<=` | boundary: vertex exactly -tolerance behind a face |
| 627:44, 627:90 (4) in is_cardinal_extrusion | equivalent: the vertex scan is only an early exit; the face loop alone proves a constant section |

## requirements.rs (campaign 2026-12-13, triaged 2026-12-13)

Run: Mac mini, commit a412d45, cargo-mutants 27.1.0,
`H4_OUT=<dir> bench/h4_mutants.sh requirements 'release_gate|gate_status|effective_verdict|approval_state|evidence_rank|traceability_errors'`.
16 caught / 46 missed / 6 unviable / 0 timeout. requirements.rs changed a lot since a412d45
(waivers, PR 268): `gate_status` gained the WAIVED row state and `release_gate` the waiver step, so lines moved by
about 150. Each survivor was mapped to main e4cfae7 by function and code. Where the cargo-mutants diff still applied
(patch with offset) it was applied as is; where it did not (gate_status, the proven/empirical arms, release_gate after
the waiver step) the same operator was changed by hand on the current code. No mutated code had disappeared, so none
is "code changed, not re-measured"; the one new operator (`!= Covered::Waived` in gate_status) was not in the run.

cargo-mutants runs only the scad-checks tests; approval_state and release_gate are tested end to end by
`crates/scad-check/tests/requirements_cli.rs`. Those mutants were re-run single-mutant against
`binary(requirements_cli) & test(/approv|release|define_receipt/)`, gate_status and effective_verdict against
`requirements::` lib tests. variant_cascade_cli (205 s for one test on the loaded mini) and the shell fixtures were not run.

New tests: `h4_gate_status_keeps_verdict_order_evidence_minimum_and_tbr`,
`h4_pass_record_inside_its_limit_stays_pass_for_each_bound_and_sense` (requirements.rs), and an INCONCLUSIVE global
check step in `release_gate_completes_only_when_every_step_passes` (requirements_cli.rs).

| Mutant (a412d45 line:col) | Status |
|---|---|
| 740:42 `==`→`!=` (gate_status FAIL row) | killed by new test (hand edit): a FAIL row gave NOT CHECKED; also by `waiver_applies_only_to_nonpass_nonfail_and_expiry_is_injected` (added after a412d45) |
| 743:42 `==`→`!=` (INCONCLUSIVE row) | killed by new test (hand edit) and the waiver test |
| 746:42 `!=`→`==` (now `!= Pass && != Waived`) | killed by new test (hand edit): an UNVERIFIED row passed |
| 754:48 `>`→`==`, `<`, `>=` (evidence minimum) | killed by new test (hand edit): MEASURED passed a PROVEN minimum (`==`, `<`), failed a MEASURED one (`>=`) |
| 761:58 `==`→`!=` (tbr) | killed by new test and the waiver test (diff applied) |
| 824:9, 825:9 delete arm proven / empirical | killed by new test (hand edit): a PASS record inside its limit became INCONCLUSIVE |
| 829:9, 830:9 delete arm at_most / at_least | killed by new test (diff applied) |
| 1215:13 `\|\|`→`&&` (stale receipt) | killed by existing CLI tests `approval_rechecks_declarations_before_publishing_and_status_reports_stale`, `approval_is_voided_by_a_changed_spec_geometry_or_checker` |
| 1231:19 guard → false, 1231:28 `==`→`!=` | killed by existing CLI test `approval_is_voided_by_a_changed_spec_geometry_or_checker` |
| 1256:36, 1266:38, 1274:35, 1277:39, 1281:30, 1282:43, 1283 (4), 1285 (3), 1305:28 in approval_state | killed by existing CLI test `approval_is_voided_by_a_changed_spec_geometry_or_checker` (1305 also by the stale test) |
| 1231:19 guard → true | report-only: an unreadable (not missing) lock reports WAITING instead of VOID; `approved` is false both ways and status exits 2 |
| 1529:17, 1530:17 `\|\|`→`&&` in release_gate | killed by existing CLI test `approval_rechecks_declarations_before_publishing_and_status_reports_stale` |
| 1551:13 delete arm FAIL | killed by existing CLI test `release_gate_completes_only_when_every_step_passes` |
| 1559:13 delete arm INCONCLUSIVE | killed by the new INCONCLUSIVE step in `release_gate_completes_only_when_every_step_passes` (hand edit): an INCONCLUSIVE global check exited 2 (not checked) instead of 5 |
| 1567:13 delete arm PASS/SKIP/ADVISORY | killed by existing CLI test `release_gate_completes_only_when_every_step_passes` |
| 1568:13 delete arm None | equivalent: the `_` arm below returns the same UNVERIFIED block |
| 1589:61 `==`→`!=` (tbr filter) | killed by existing CLI tests `release_gate_completes_only_when_every_step_passes`, `validate_approval_release_gate_uses_unmodified_real_receipt` (hand edit) |
| 1591:8 delete `!` (tbr) | killed by existing CLI tests `release_gate_completes_only_when_every_step_passes`, `validate_approval_release_gate_uses_unmodified_real_receipt` (hand edit) |
| 1613:70 `==`→`!=` (profile requirement ids) | killed by existing CLI test `release_gate_completes_only_when_every_step_passes` (hand edit) |
| 1620:21, 1620:38, 1620:54 (coverage block) | killed by existing CLI tests `release_gate_completes_only_when_every_step_passes` (all three) and `validate_approval_release_gate_uses_unmodified_real_receipt` (`\|\|` and first `==`) (hand edits) |
| 1630:36 `>`→`==`, `<`, `>=` (evidence lines) | killed by existing CLI test `release_gate_completes_only_when_every_step_passes` |
| 1636:21 `==`→`!=` | killed by existing CLI tests `release_gate_completes_only_when_every_step_passes`, `validate_approval_release_gate_uses_unmodified_real_receipt` |
| 1636:66 `\|\|`→`&&` | **decided 2026-12-15 (owner)**: a WAIVED row skips the evidence minimum in release_gate, as in gate_status; pinned by CLI test `release_gate_does_not_apply_evidence_minimum_to_a_waived_row`. With waived rows skipped, `weak` and `gate_verdict == NotApplicable("evidence")` are set by the same rows, so `\|\|`→`&&` is now equivalent |

## wear.rs (campaign 2026-12-13, triaged 2026-12-13)

Run: Mac mini, commit a412d45, cargo-mutants 27.1.0,
`H4_OUT=<dir> bench/h4_mutants.sh wear 'judge_item|run'`. Scope: `judge_item`, `run`.
95 caught / 37 missed / 11 unviable / 0 timeout. wear.rs changed since a412d45 only in
`finite_nonnegative`/`ambient_temperature` (JSON number reading) and its tests; lines after 176 moved up by one, the
two functions under test are unchanged. Every survivor was re-applied from its cargo-mutants diff to main e4cfae7 and
run against all `wear::` tests (single-mutant runs): 20 killed, 17 survive, all of them listed below with a reason.
The wear shell fixtures were not re-run.

New tests: `h4_igus_values_exactly_at_their_limits_pass_and_just_over_fail`,
`h4_igus_row_against_another_counterface_is_inconclusive`,
`h4_rtp_speed_or_pressure_outside_the_tested_conditions_is_inconclusive_unless_it_fails`,
`h4_run_maps_item_verdicts_and_igus_items_need_no_budget`.

| Mutant (a412d45 line:col) | Status |
|---|---|
| 364:57 `&&`→`\|\|` (row matched without its counterface) | killed by new test (counterface): an igus row tested on a steel shaft PASSed an aluminium shaft |
| 437:15 `>`→`>=` (PV limit) | killed by new test (limits): PV exactly 0.5 = pv_max must pass |
| 460:25 `>`→`==` (pressure limit) | killed by new test (limits): 80 MPa > 75 MPa p_max PASSed |
| 460:25 `>`→`>=` | killed by new test (limits): exactly 75 MPa must pass |
| 479:13 delete arm `"rotating"` | killed by new test (limits): 1.2 m/s rotating > 1.0 m/s PASSed |
| 481:13 delete arm `"linear"` | killed by new test (limits): 4.5 m/s linear > 4.0 m/s PASSed |
| 485:22 `>`→`>=` (speed limit) | killed by new test (limits): exactly 1.0 m/s rotating must pass |
| 558:26, 558:43, 558:63 `\|\|`→`&&` (tested-condition window) | killed by new test (RTP conditions): 0.2 m/s below the tested 0.25 m/s PASSed instead of INCONCLUSIVE |
| 558:55 `<`→`==` | killed by new test (RTP conditions): 0.2 MPa below the tested 0.28 MPa PASSed |
| 602:33 `>`→`==`, `>`→`>=` (final PV verdict) | killed by new test (limits) |
| 666:24 `!=`→`==` | killed by new test (RTP conditions): a mismatched condition hid a depth FAIL as INCONCLUSIVE and PASSed the in-budget case |
| 798:31 delete `!`, 800:35 `==`→`!=`, 800:53 `==`→`!=` in run | killed by new test (run): an igus item without life_h/max_wear_mm became USAGE |
| 821:21 delete arm `Inconclusive` in run | killed by new test (run): PASS + INCONCLUSIVE items folded to PASS |
| 844:9 delete arm `Pass`, 845:9 delete arm `Fail` in run | killed by new test (run) |
| 351:38 `&&`→`\|\|` | equivalent (usage-only): the budget fields stop being required in validate_item for an RTP item, but `run` validates them first (line 798) and judge_item still returns Err "wear_factor row requires life_h" |
| 800:41 `&&`→`\|\|` in run | equivalent (usage-only): run stops requiring the budget, judge_item's own validate_item then rejects the item; USAGE either way |
| 377:49, 385:45 `>`→`>=` | boundary, stricter: ambient exactly 10 C from the test temperature becomes INCONCLUSIVE |
| 424:60 `&&`→`\|\|` | report-only: adds the "RTP test temperature assumed" assumption line to more records |
| 435:39, 457:39 `&&`→`\|\|` | stricter: the first pv_limit row (igus) is also applied to RTP items, which can only add a FAIL |
| 513:21, 514:21 `&&`→`\|\|` | equivalent for the verdict: the sample set may include rows of another counterface, but such an item has no matched row and ends INCONCLUSIVE ("no cited row") before any PASS |
| 538:15 `<`→`<=`, 538:37 `>`→`>=` | boundary, stricter: PV exactly at the tested window's edge becomes INCONCLUSIVE |
| 558:55 `<`→`<=` | boundary, stricter: pressure exactly 0.28 MPa |
| 558:75 `>`→`==`, `>`→`>=` | equivalent with the shipped catalogue: inside the tested PV window [0.07, 0.35], pressure above 1.4 MPa forces speed below 0.35/1.4 = 0.25 m/s = min speed, so the speed clause already flags it (`>=` is the boundary case) |
| 635:77 `*`→`/` | equivalent: the exact-row test runs only for PV inside the window (at most 0.35), so `pv.abs().max(1.0)` is 1 and `* 1` = `/ 1` |
| 641:49 `>`→`>=` | equivalent: a PV equal to a row's PV is taken by the exact-row branch above, so the bracket search never sees equality |
| 661:36 `>`→`>=` | boundary, stricter: depth exactly at max_wear_mm |

## printability.rs (campaign 2026-12-13, triaged 2026-12-13)

Run: Mac mini, commit a412d45, cargo-mutants 27.1.0,
`H4_OUT=<dir> bench/h4_mutants.sh printability 'thick_section_verdict|report_overhang|report_bed_contact|report_build_volume|report_knife_edges|is_convex'`.
42 caught / 69 missed / 1 unviable / 0 timeout. printability.rs is unchanged since a412d45 (only tests.rs grew), so the
line numbers are current. The regex also matched four field-deletion mutants in `restricted_drain` and `run_measured`.
The five candidate kills were re-applied from their diffs and run against the new tests (single-mutant runs): 4 killed,
1 (1699) survives as listed. The printability shell fixtures were not re-run.

New tests: `h4_tiny_hollow_is_still_not_convex`, `h4_drain_grid_too_coarse_for_the_drain_is_unresolved_not_clear`,
`h4_thick_section_bound_uses_root_three_times_the_pitch`, and a `json.is_some()` assertion in
`printability_degraded_and_usage_paths_are_covered`.

| Mutant | Status |
|---|---|
| 588:52 `*`→`+` in thick_section_verdict | killed by new test: with pitch 3 mm the bound 9 + sqrt(3) + 3 = 13.73 PASSed a 14 mm limit that 9 + 3 sqrt(3) = 14.2 leaves undecided |
| 684:56 `/`→`*` in is_convex | killed by new test: on a 2 um hollow cube the scaled distance falls under the tolerance and the hollow became convex (the convex shortcut skips the drain grid) |
| 781:9 delete field `unresolved` in restricted_drain | killed by new test: an undecidable drain grid (1000 mm part, 3.5 mm drain) returned "no trapped core" |
| 1712:13 delete field `json` in run_measured (DEGRADED) | killed by the new assertion |
| 1699:13 delete field `json` in run_measured (thick-section INCONCLUSIVE) | never PASS: the verdict stays INCONCLUSIVE; the dropped records leave coverage UNVERIFIED |
| 266:85 `+`→`-` in report_build_volume | boundary, stricter: extent within 1e-6 mm of the bed |
| 323 (4), 324 (2), 334 (3) in report_overhang | report-only: the percentage, worst-face angle and "small regions ignored" text |
| 359:26 (3) in report_overhang | report-only: whether the arc/teardrop hint is appended to an UNSUPPORTED OVERHANG failure that is pushed anyway |
| report_knife_edges, all 11 (370–388) | report-only: the function only writes a WARN line; it has no failures argument |
| report_bed_contact, all 31 (411–452) | report-only: the function only writes a WARN line; it has no failures argument |
| 589:20, 591:27 `>`→`>=` in thick_section_verdict | boundary, stricter: sampled max or bound exactly at the limit |
| 668:65 `>`→`==`, `>=` in is_convex | speed only: the size cap only skips the exact convexity test; without it the test runs in full |
| 685:24 `>`→`>=`, 685:66 `<`→`<=` | equivalent: volume exactly 0 already returned false |
| 685:42 `>`→`>=`, 685:84 `<`→`<=` | boundary: vertex exactly at the tolerance |
| 1182:9 delete field `profile` in run_measured | equivalent: `options.profile` is not read after this line (the resolved `profile` binding is used) |

## metrology: fit, conformance, deviation, flatness (campaign 2026-12-13, triaged 2026-12-14)

Run: Mac mini, commit a412d45, cargo-mutants 27.1.0, `H4_OUT=<dir> bench/h4_mutants.sh metrology/<stem> '<regex>'`
with regex fit `compare_to_reference|deviations|fit`, conformance `assess|limits`, deviation `analyze`, flatness
`min_zone_flatness`. Since a412d45 only conformance.rs changed (one test added,
`record_lists_guard_band_and_every_named_u_component`), so every line:column below is current on main 61f85ba.
Every one of the 102 missed mutants was re-applied singly from its cargo-mutants diff to the branch (new tests
included) and run against all lib tests of its module (`metrology::<stem>::`, debug profile); each "killed" below
is such a run, not an argument.

New tests (all prefixed `h4_`): fit `line_and_plane_report_their_own_residual_rms_and_separation`,
`overflowing_residual_rms_is_an_error_not_infinity`, `circle3d_comparison_checks_the_normal_and_circle2d_does_not`;
conformance `each_invalid_input_alone_is_rejected`, `reported_probabilities_keep_far_tail_precision_and_sum_to_one`,
`guard_band_limits_follow_an_offset_and_a_scaled_tolerance`; deviation `each_non_finite_parameter_is_rejected`,
`summary_statistics_unmatched_count_and_cluster_peak`, `coverage_uses_stratum_midpoints_and_percent_of_nominal_area`,
`flagged_points_in_adjacent_z_cells_form_one_cluster`; flatness `collinear_points_are_not_reported_flat`,
`thin_tetrahedron_zone_scales_and_shifts_with_the_points`, and the ignored bug reproducer
`thin_tetrahedron_zone_does_not_depend_on_point_order`.

**Bug found (fixed in the same PR: o1/o2 are now negated with `n`):** flatness.rs:155-157. When the edge-edge normal is flipped (`o1 > o2`), the code negates
`n` but only swaps `o1`/`o2` instead of negating them, so the contact and between checks compare against the wrong
offsets and reject the candidate. For a thin tetrahedron whose true zone is 1.0 (edge-edge), 24 of the 48 point orders
and mirror images report the face-vertex zone 1.96 instead. The width can only come out too large (every candidate is a
real enclosing slab), so it never turns a FAIL into a PASS, but it can FAIL a conforming part and it breaks
"minimum zone". The regular tetrahedron test passes because its three opposite-edge pairs give the same width.

### fit.rs

| Mutant (line:col) | Status |
|---|---|
| 104:28 `/`→`%`, `*`; 104:41 `-`→`+`, `/` (plane separation ratio) | killed by new test (residual rms and separation): ratio 2 for semi-axes 3, 2, 1 |
| 118:29 `==`→`!=` (plane vs line residual) | killed by new test: plane rms became the distance to the normal axis |
| 124:54 `/`→`%`, `*` (rms) | killed by new test |
| 129:25 `\|\|`→`&&` (non-finite result) | killed by new test (overflow): coordinates of 1e200 gave rms = inf as Ok |
| 677:32 `==`→`!=` in deviations | killed by new test (circle3d): a Circle3d with a tilted normal passed compare_to_reference |
| 722:36 `>`→`>=` in compare_to_reference | boundary, stricter: deviation exactly equal to the tolerance |

### conformance.rs

| Mutant (line:col) | Status |
|---|---|
| 43:9, 44:9, 45:9, 48:9 `\|\|`→`&&` (input check) | killed by new test (invalid inputs): with `&&` textually inserted, one non-finite input (e.g. lower = -inf, which PASSed value 0) or a blank component name got through; 45:9 and 48:9 also by `record_lists_guard_band_and_every_named_u_component` (added after a412d45) |
| 47:47 `\|\|`→`&&` (blank name) | killed by new test and by `record_lists_guard_band_and_every_named_u_component` |
| 49:9 `\|\|`→`&&` | equivalent: `&&` binds tighter, so only `!p_accept.is_finite() && !p_reject.is_finite()` changes; a non-finite probability is still rejected by the (0.5, 1) range check at line 68 |
| 60:9, 61:9 `\|\|`→`&&`; 60:46 `<`→`==` | killed by new test: a negative component next to a positive one was accepted |
| 60:46 `<`→`<=` | killed by new test: a zero component next to a positive one is valid and was rejected |
| 68:39 `\|\|`→`&&` | killed by new test: p_accept 0.4 was accepted |
| 72:30 `\|\|`→`&&` | killed by new test: u_c overflow (1e200) and underflow (1e-200 → 0) were accepted |
| 77:31 guard → true, 77:38 `&&`→`\|\|`, 77:43 `<=`→`>` | killed by new test (far tail): above the upper limit the inside formula gives p_c = 0 instead of 7.6e-24 |
| 77:31 guard → false, 77:33 `>=`→`<` | equivalent up to rounding: inside the limits both formulas are the same sum in another order (≤ 1 ulp); below the lower limit both subtract numbers near 1 (absolute error ≤ 1e-16, inside the documented 1e-7) |
| 86:19 `-`→`+`, `/` (p_nc) | killed by new test: p_c + p_nc = 1 and the record's p_nc |
| 98:9 delete arm, 98:69 `-`→`+`, `/` (two-sided rejection) | killed by new test (guard band) and by `record_lists_guard_band_and_every_named_u_component` |
| 148:20 `+`→`-`, `*` (upper-only rejection limit) | killed by new test: rejection starts at h + z u |
| 157:33 `*`→`+`, `/`; 165:25 `*`→`+`, `/` (bisection brackets ±20 u) | killed by new test: at u = 200 the bracket no longer contains the rejection limit (not scale-invariant) |
| 158:28, 158:33, 164:20, 164:25 (bracket midpoint) | killed by new test: on the off-centre tolerance (9.95, 10.05) the bracket passes the peak and the bisection converges to the wrong side |
| 154:21 `<`→`<=`, 161:25 `<`→`<=` | boundary: peak or bisection value exactly equal to p |

### deviation.rs

| Mutant (line:col) | Status |
|---|---|
| 96:9 `\|\|`→`&&` (parameter check) | killed by new test: a NaN or infinite max-match or sampling radius was accepted |
| 159:17 delete `!`; 159:72 `/`→`%`, `*` (mean) | killed by new test (statistics): mean 0.25 of 0.1..0.4 |
| 161:48 `-`→`+`, `/`; 161:75 `/`→`%`, `*` (std) | killed by new test: population std sqrt(0.0125) |
| 169:46 `*`→`+`, `/` (percentile rank) | killed by new test: nearest-rank P1/P5/P50/P95/P99 of four values |
| 278:28 `>`→`==`, `<` (cluster peak) | killed by new test: the peak of a 0.3/0.4 cluster stayed 0.3 |
| 286:38 `-`→`/` (unmatched) | killed by new test: 6 points, 4 matched |
| 197:15 `+=`→`-=`, `*=`; 293:37 `>`→`==`, `<`; 294 (4) (uncovered percent) | killed by new test (coverage): 25 mm² of the 100 mm² plate = 25 % |
| 208:35 `+`→`-` (stratum midpoint) | killed by new test (coverage): with radius 10 the strata are 2×2 per triangle; shifted samples left 0 mm² uncovered instead of 25 |
| 245:87 `+`→`*` (z neighbour cell) | killed by new test (z cells): two flagged points 0.2 mm apart in cluster cells 4 and 5 became two clusters |
| 245:63, 245:75, 245:87 `+`→`-` | equivalent: dx, dy, dz run over -1..=1, so `key - d` visits the same 27 cells |
| 101:47 `<`→`<=` | boundary, stricter: a closed mesh with signed volume exactly 0 is rejected |
| 137:38 `*`→`/` | equivalent: dividing by ±1.0 is exact |
| 137:62 `<`→`<=` | report-only: only a point exactly on the surface changes, from 0.0 to -0.0; it is never flagged (tolerance > 0) |
| 147:39 `>`→`>=` | boundary, stricter: deviation exactly equal to the tolerance band is flagged |
| 171:39 `-`→`+`, `/` (rank clamp) | equivalent: ceil(n p) ≤ n for p ≤ 1, so the `min(len - 1)` clamp never binds |
| 278:28 `>`→`>=` | equivalent: equal |deviation| in one cluster has the same sign (clusters are sign-consistent), so the peak value is the same |
| 293:37 `>`→`>=` | boundary: total nominal area exactly 0 |

### flatness.rs

| Mutant (line:col) | Status |
|---|---|
| 42:19 guard → true | killed by new test (collinear): four collinear points took the isotropic fallback and returned a PLANAR width 0 instead of an error |
| 105:34 `*`→`/` (between tolerance) | killed by new test `h4_rotated_thin_tetrahedron_keeps_its_edge_edge_zone_at_large_scale` (proven in release on main after the order-bug fix: the absolute tolerance loses the edge-edge zone at scale 1e3 and 1e6). The scale/shift test killed it only on the pre-fix code |
| 105:34 `*`→`+` (between tolerance) | equivalent: a tolerance of about the extent only admits more candidates, and every candidate width is the hull's support width in its direction, a real enclosing zone ≥ the minimum (survives both repro2 runs) |
| 149:38 `*`→`/`, 149:49 `*`→`+`, `/` (parallel-edge skip) | killed by new test (scale/shift): at scale 1e-7 or 0.5 every edge pair was skipped |
| 166:35 `-`→`/`, 168:31 `-`→`+` | killed by new test (scale/shift): at offset 100 the lower contact check fails |
| 144:20 `+`→`-` | killed in the debug test profile only (`i - 1` overflows at i = 0 and every flatness test panics). In the campaign's release profile it wraps, so pairs (0, k ≥ 2) are skipped: fewer candidates, width can only grow (stricter) |
| 144:20 `+`→`*` | equivalent: `j` from `i` adds only the pair (i, i), whose cross product is zero and is skipped |
| 47:29 `+=`→`-=`, `*=`; 47:37 `/`→`%`, `*` (fallback mean) | equivalent up to rounding: the mean only places the origin of the affine rescaling before the hull; the hull is affine-invariant and every width is measured on the input points |
| 112:36 `\|\|`→`&&` | report-only: a degenerate face then fails at line 116 ("non-finite face normal") instead of line 113; Err either way |
| 166:55 `&&`→`\|\|`, 169:17 `&&`→`\|\|`, 170:29 `\|\|`→`&&` | equivalent: they only admit more edge-edge directions; every candidate's width is the support width of the hull in its direction, a real enclosing zone ≥ the minimum, so the minimum is unchanged |
| 155:19 `>`→`>=` | equivalent: at o1 = o2 the swap is a no-op and such a candidate is rejected either way in a non-planar cloud |
| 155:19 `>`→`==` | killed after the bug fix by `h4_thin_tetrahedron_zone_does_not_depend_on_point_order` (proven: the flipped half of the edge pairs is no longer handled) |
| 156:28 delete `-` | killed after the bug fix by `h4_thin_tetrahedron_zone_does_not_depend_on_point_order` (proven: offsets negated without flipping `n` reject the true zone) |

## metrology: icp (campaign 2026-12-13, triaged 2026-12-14)

Run: Mac mini, commit a412d45, cargo-mutants 27.1.0, `H4_OUT=<dir> bench/h4_mutants.sh metrology/icp 'register|diagnose|iterate'`.
icp.rs is unchanged between a412d45 and main be7ba8e, so every line:column below is current. Every one of the 25 missed
mutants was re-applied singly from its cargo-mutants diff to the branch (new tests included) and run against all lib
tests of the module (`metrology::icp::`, debug profile); each "killed" below is such a run, not an argument.

New tests (all prefixed `h4_`): `each_invalid_max_match_is_rejected`, `six_exact_points_register_in_one_iteration`,
`fewer_than_six_matches_is_an_error_naming_the_count`, `pure_translation_takes_a_second_iteration_to_confirm`,
`multi_start_keeps_the_start_with_the_lowest_rms`, `long_rod_roll_is_solved_when_conditioned_below_the_limit`,
`noisy_box_iteration_count_is_pinned`, `weak_direction_of_an_offset_cylinder_is_a_unit_twist_about_its_axis`,
`part_far_from_origin_stops_when_rms_stops_changing`. `iterations` is pinned because the scan record reports it
(`scad-check/src/cmd/scan.rs`, `resolve.iterations`).

| Mutant (line:col) | Status |
|---|---|
| 106:42 `\|\|`→`&&` (max_match check) | killed by new test (invalid max_match): 0, NaN and ±inf got past the check (inf/NaN then failed later with another message, 0 is a usable limit) |
| 135:22 guard → true | killed by new test (multi-start, seed 14): the last successful start (19) is in the worse of the two converged pose groups |
| 135:60 `<`→`==`, `>` | killed by new test (multi-start, seed 11): the first successful start (8) is in the worse pose group |
| 135:60 `<`→`<=` | equivalent: only an exact rms tie changes the kept start |
| 156:24 `<`→`==` | killed by new tests: fewer than 6 matches no longer gives "only N scan points lie within"; exactly 6 exact matches are rejected |
| 156:24 `<`→`<=` | killed by new test (six exact points): exactly 6 matches are rejected |
| 172:21 `*`→`+` (facet skip threshold) | killed by new test (long rod): the threshold grows with the point count, so the observable roll (condition ~7e3) of an 800 mm rod with 60k points is skipped and a 1° roll is left |
| 172:57 `<`→`<=` | boundary: s² · 1e4 exactly equal to s_max² |
| 172:65 `*`→`+`, `*`→`/` | **CAUGHT** 2026-12-15 by new test `h4_facet_weak_direction_is_not_moved_even_when_smooth_normals_see_it` (both exact names in `data/mutant-campaign/m158-icp172` `caught.txt`, release, `--lib metrology::icp`). The mutants skip a facet direction only when s² · 1e4 < 2 s_max (`+`) or < 1 (`/`); since s_max² ≥ trace/6 ≥ N/6, both skip fewer directions than s² · 1e4 < s_max² once s_max > 2. Earlier fixtures failed because on a box smooth = facet normals and on cylinders/spheres the facet-weak twist is also smooth-weak, so the `weak_directions` projection removes the extra step anyway. The new fixture is an 8 x 6 rod with a 15° end taper: 10 000 side points plus 2 taper points, shifted 0.5 mm in x. x is facet-weak (only the taper points see it, condition ≫ 1e4, s ≈ 0.37 > 0.01 and > √(2 s_max)/100) but smooth-observable (side corner normals lean towards the taper), so main leaves x at the start while both mutants move it ~0.5 mm. |
| 193:41 `+`→`*` (motion) | killed by new tests: a pure shift stops after 1 iteration (rotation step ≈ 0 makes the product 0); noisy box iteration count changes |
| 193:33 `*`→`+` | killed by new tests: the motion can no longer go below 1e-9, so the exact six-point and shift cases take an extra iteration |
| 193:33 `*`→`/` | killed by new test (pinned iteration count): rotation steps are measured in rad / radius instead of mm, the noisy box stops at 20 instead of 21 iterations |
| 194:29 `\|\|`→`&&` | killed by new tests: both stop rules must hold, so exact cases take an extra iteration and the part 1e8 mm from the origin exceeds 100 iterations |
| 194:22 `<`→`==` | killed by new tests: the motion stop never fires, exact cases take an extra iteration |
| 194:22 `<`→`<=` | boundary: motion exactly 1e-9 mm |
| 194:55 `<`→`==`; 194:42 `-`→`+`, `/` (rms-change stop) | killed by new test (far part): at 1e8 mm rounding keeps every step above 1e-9 mm; main stops on the rms change after 32 iterations, the mutants fail with "ICP exceeded 100 iterations" |
| 194:55 `<`→`<=` | boundary: rms change exactly 1e-11 |
| 214:44 `>`→`>=` | boundary: condition number exactly 1e4 |
| 216:63 `/`→`%`, `*` (undo size scaling) | report-only (2026-12-15): the mutant changes only the reported direction vector, never whether `weak_direction` is `Some`; `scad-check/src/cmd/scan.rs` decides the verdict from `weak_direction.is_some()` and `rejected_fraction` (lines 611, 167) and prints or serialises the vector only (lines 662, 715). Earlier note: when the weakest twist is a pure rotation or a pure translation about the centroid, the moved twist is linear in `w` and the final normalisation cancels the scale (the offset-cylinder test passes under both); only a mixed screw weak direction would show it, and no deterministic case was built |
| 220:25 `/`→`*` (normalise) | killed by new test `h4_weak_direction_of_an_offset_cylinder_is_a_unit_twist_about_its_axis` (unit-length check) |

## Reproduction (AC-R6.2, AC-R10.2), 2026-12-14

`bench/h4_mutants.sh metrology/flatness 'min_zone_flatness'` was run twice at the same time on the same commit
be7ba8e (two worktrees, CARGO_BUILD_JOBS=3 RUST_TEST_THREADS=3, cargo-mutants 27.1.0, release profile; outputs
`data/mutant-campaign/repro2-a` and `repro2-b` on the Mac mini). The sorted caught (46), missed (12), timeout (0) and
unviable (1) lists are identical: `diff` is empty for all four.

An earlier re-run on a412d45 differed from the original campaign by two mutants (105:34 `/`, 169:17 `&&`→`||`) that
were "caught" only by `model::tests` failures. Those tests were flaky in parallel because `local_feature_mesh` wrote
`scad-feature-<pid>-<part>.stl` for every call (main: 2/8 parallel runs failed); fixed in #285 (0/15). No kill in the
original 2026-12-13 campaign came only from `model::tests` (all 8 checkers' logs checked).

### Scripted reproduction with `bench/h4_repro.sh`, 2026-12-15

`bench/h4_repro.sh <checker> [regex]` runs `h4_mutants.sh` twice in sequence and compares the sorted caught, missed,
timeout and unviable lists (exit 0 identical, 1 different, 4 setup error; `--compare DIR_A DIR_B` compares two
existing outputs). Run on 3f8750b in a throwaway worktree on the Mac mini: `H4_OUT=… sh bench/h4_repro.sh
metrology/flatness 'frame|normalize'` (CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2 nice -n 19, cargo-mutants 27.1.0, release
profile, 12 mutants, about 17 min per run). Exit 0: caught 6/6, missed 6/6, timeout 0/0, unviable 0/0, all four lists
identical.

The six missed mutants are in the helpers `normalize` (232:28 `||`→`&&`, 236:12 `/=`→`*=`) and `frame` (242:30 `<`→`==`,
`>`, `<=`; 248:28 `/`→`*`). These functions are outside the recorded campaign scope (`min_zone_flatness`), so they are
not in the summary table above and are not triaged yet.

## feature_discovery.rs, campaign part 2 (AC-R6.1)

Campaign commit: `50535cad129369de647ef1bb7b59301be0626484`, cargo-mutants 27.1.0, release profile. The two
read-only runs are `p2_scad-mesh_feature_discovery_s0` and `_s1`; their `missed.txt` files contain 65 and 108
survivors (173 total). Across both runs: 287 caught, 173 missed, 2 unviable, 2 timeouts. `feature_discovery.rs`
had the same SHA-256 at the campaign commit and before this task (`692ff564d5df92107379d1df6ae03f6e9659d68e81af9c65b96df753726f2b00`): no production change needed to remap.

New focused tests:
`h4_vector_and_triangle_primitives_preserve_scale`,
`h4_circle_fit_recovers_offset_five_and_six_point_rings`,
`h4_tilted_cylinder_reports_axis_point_direction_and_confidence`,
`h4_sub_ninety_degree_cylinder_arc_is_not_a_candidate`, and
`h4_stepped_and_pocket_candidates_report_sizes_confidence_and_wall_count`, alongside the three earlier H4 inventory
tests. Fixtures are synthetic meshes or direct small point sets. They measure center, radius, residual, axis point and
direction, angular coverage, confidence, candidate kind, dimensions, depth and open sides. No production code changed.

The exact 173 names from `fd-survivors-ed8a450.txt` were selected by an anchored regex made from each full mutant
name; a line-only regex selected 302 mutants and was stopped before the campaign. The final cargo-mutants run on the
updated tests was 39 caught, 134 missed, 0 unviable, 0 timeouts. `caught.txt` and `missed.txt` were read. New tests
account for the caught mutants below:

| Mutants | Status and test |
|---|---|
| 49:8 `>`→`>=`; 53:5 return→`1.0`; 58:9 `*`→`+`/`/` | CAUGHT by `h4_vector_and_triangle_primitives_preserve_scale` |
| 88:21 `<`→`==`/`<=`; 108:21,109:21 `+=`→`-=`; 128:29 `-=`→`+=`; 133:13 delete `-`, 133:22 `/`→`%`/`*`; 134:13 delete `-`, 134:22 `/`→`%`/`*`; 135:16 `*`→`+`, 135:20 `+`→`-`/`*`, 135:24 `*`→`+`; 147:20 `*`→`+` | CAUGHT by `h4_circle_fit_recovers_offset_five_and_six_point_rings` |
| 230:41 `+`→`*`; 250:37 `-=`→`+=`; 312:36 `-`→`/`; 316:31 `+`→`-`/`*`; 318:30 `+`→`*`; 323:31 `-`→`+`; 326:31 `>`→`==`/`<`; 327:33 `<`→`==`/`>`; 329:23 delete `-`; 333:36 `/`→`%`/`*`, 333:45 `*`→`+` | CAUGHT by `h4_tilted_cylinder_reports_axis_point_direction_and_confidence` |
| 354:40 `||`→`&&`; 354:74 `<`→`==` | CAUGHT by `h4_sub_ninety_degree_cylinder_arc_is_not_a_candidate` |
| 605:29 `+`→`-`/`*` | CAUGHT by `h4_stepped_and_pocket_candidates_report_sizes_confidence_and_wall_count` |
| 175:28 `<=`→`>` | EQUIVALENT: only reverses the order of identical edge endpoints; both branches construct the same key when `a == b` |
| 183:27 `&&`→`||` | EQUIVALENT: adds self-edges to adjacency; the traversal has already marked the current face seen and does not enqueue it again |
| 91:33 `<`→`==`/`>`/`<=`; 116:32 `<`→`==`/`<=`; 149:9 `/`→`%`/`*` | OPEN: current point sets do not hit the singular-pivot boundary or exercise a nonzero residual strongly enough to distinguish the RMS denominator |
| 164:17 `<`→`==`/`<=`; 172:61 `*`→`/`; 174:36 `+`→`*`; 174:67 `*`→`/`; 221:31 `+=`→`-=`; 230:41 `+`→`-`; 240:28 `<`→`==`/`<=`; 257:60 `>`→`==`/`>=`; 261:27 `<`→`==`/`<=`; 268:19 `<`→`==`/`<=`, 268:26 `||`→`&&`, 268:38 `>`→`==`/`>=`, 268:47 `*`→`+`/`/`; 277:58 `*`→`+`/`/`, 277:67 `+`→`-`; 282:24 `<`→`==`/`<=`; 285:50 `<`→`<=` | OPEN: face-count, welding, smooth-region and cylinder-fit gates can change whether a candidate survives; current fixtures do not isolate their boundary cases |
| 312:36 `-`→`+`; 312:48 `<`→`==`/`<=`; 326:31 `>`→`>=`; 327:33 `<`→`<=`; 333:45 `*`→`/`, 333:52 `-`→`+`/`/`, 333:63 `/`→`%`/`*`, 333:73 `*`→`+`/`/`; 335:29 `*`→`+`; 354:34 `<`→`==`/`<=`, 354:74 `<`→`<=`; 361:20 `==`→`!=`; 362:35 `-`→`+`/`/`, 362:66 `<`→`==`/`<=`; 363:74 `>`→`==`/`<`/`>=`; 364:41 `-`→`+`/`/`, 364:49 `*`→`+`/`/`, 364:74 `<`→`==`/`<=` | OPEN: duplicate, threshold and candidate-field variants need near-coincident axes, exact cutoffs or noisy fitted geometry not covered by the fixtures |
| 378:38 `+`→`-`/`*`; 379:31 `-`→`+`/`/`, 379:54 `<`→`==`/`<=`; 382:51 `>`→`==`/`>=`; 395:43 `>`→`==`/`>=`, 395:50 `||`→`&&`, 395:59 `>`→`==`/`>=`; 398:40 `-`→`+`/`/`; 418:75 `+`→`-`; 423:43 `-`→`+`; 432:61 `>`→`>=`; 433:25,434:25 `&&`→`||`; 439:63 `&&`→`||`, 439:94 `*`→`+`/`/` | OPEN: coaxial-step matching and annulus-evidence variants need independently varied offsets, depths and shoulder geometry |
| 445:17 `*`→`+`/`/`, 445:46 `-`→`+`/`/`; 446:17 `/`→`%`; 447:29 `<`→`==`/`<=`; 466:30 `-`→`+`/`/`; 505:57 `>`→`>=`; 539:38 `*`→`+`/`/`; 540:17 `<`→`==`/`<=`; 546:31 `-`→`+`/`/`, 546:44 `<`→`==`/`<=`; 559:39 `<`→`<=`; 560:55 `>`→`>=`; 561:45 `>`→`>=`, 561:74 `-`→`+`; 562:45 `<`→`<=`, 562:74 `+`→`-`; 565:46 `-`→`+`/`/`, 565:62 `<=`→`>`; 566:33,567:33,568:33 `||`→`&&`; 566:49,567:49,568:49 `-`→`+`/`/`; 566:65,567:65,568:65 `<=`→`>`; 579:45,580:48 `==`→`!=`; 587:18 `<`→`<=`; 605:52 `-`→`+`/`/`, 605:59 `*`→`+`/`/` | OPEN: pocket floor, wall, area, side-count and confidence predicates still need fixtures at their own cutoffs or asymmetric/open-wall examples |

Summary for the 173 survivors: 39 CAUGHT, 2 EQUIVALENT, 132 OPEN. No mutant was report-only because the affected values are part of the public `FeatureCandidate` output; no possible bug was confirmed. The original campaign's two timeouts and two unviable mutants were not survivors and were not retried.

Re-run, 2026-12-14: `cargo mutants --in-place --profile release -f crates/scad-mesh/src/feature_discovery.rs --iterate`
(cargo-mutants 27.1.0, shards 0/2 and 1/2) on main `ed8a450` (with the three H4 tests above), starting from the
campaign `mutants.out` directories, on the MacBook Pro. All 173 campaign survivors were re-tested and all 173 were
still missed: the three H4 tests kill none of them. Every row above therefore stays open.

Re-run, 2026-12-15: cargo-mutants 27.1.0, release profile, `--in-place`, one worker (27.1.0 rejects `--jobs` with
`--in-place`). Anchored `--re` selected exactly the 173 names from `fd-survivors-ed8a450.txt`; the 302-mutant line
filter was stopped and not counted. Result: 39 caught, 134 missed, 0 unviable, 0 timeouts. Separate one-mutant
checks confirmed the short-arc and tilted-axis kills. Worktree copy and output stayed under the repo because the
requested `data/mutant-campaign/job149/` path is outside the writable roots in this environment.

Round 2, 2026-12-15 (independent check on the Mac mini): cargo-mutants 27.1.0, release profile, `--in-place`,
`--test-workspace=false`, `cargo test --lib` of scad-mesh, on branch commit `0ea6e47` (three more H4 tests:
equal-diameter parallel holes, collinear cylinder fragments, three-wall pockets). Anchored `--re` selected the 132
OPEN rows of `fd-survivors-b5880ba.txt` (187 mutants at those positions). Of the 132: 38 caught, 94 missed. The 94
are listed in `data/mutant-campaign/fd-survivors-0ea6e47.txt` (outside the repo) and stay OPEN. They are in scope
for AC-R6.1: `audit.rs` matches fastener and motion axes against discovered holes and `model.rs` reconciles declared
holes with discovered ones, so a wrong candidate can change those verdicts.

Round 3, 2026-12-15: cargo-mutants 27.1.0, release profile, `--in-place`, `--test-workspace=false`, `--lib`.
The position filter generated 152 mutants because it included every available operator alternative at the survivor
positions. Exact-name intersection with `fd-survivors-0ea6e47.txt` confirms all 94 listed survivors ran: 2 CAUGHT,
92 MISSED, 0 unviable, 0 timeout. `caught.txt` and `missed.txt` were read. New tests:
`h4_axis_aligned_holes_keep_measured_direction_depth_and_through_state` and
`h4_wide_cylinder_arc_reports_its_measured_coverage`. The axis-aligned cases CAUGHT two circle-basis variants;
the 90-degree arc attempt did not produce a candidate, so the retained wide-arc check asserts measured coverage.
No survivor was shown equivalent or report-only, and no possible bug was confirmed.

| Mutants from `fd-survivors-0ea6e47.txt` | Status and reason |
|---|---|
| 91:33 `<`→`==`, `<`→`>` | **CAUGHT** by `h4_axis_aligned_holes_keep_measured_direction_depth_and_through_state`; both exact names are in `caught.txt`. |
| 91:33 `<`→`<=`; 116:32 `<`→`==`/`<=`; 164:17 `<`→`==`/`<=`; 172:61 `*`→`/`; 174:36 `+`→`*`, 174:67 `*`→`/`; 221:31 `+=`→`-=`; 230:41 `+`→`-`; 240:28 `<`→`==`/`<=`; 257:60 `>`→`==`/`>=`; 261:27 `<`→`==`/`<=`; 268:19 `<`→`==`/`<=`, 268:26 `||`→`&&`, 268:38 `>`→`==`/`>=`, 268:47 `*`→`+`/`/`; 277:58 `*`→`+`/`/`, 277:67 `+`→`-`; 282:24 `<`→`==`/`<=`; 285:50 `<`→`<=` | **OPEN**: these face-count, welding, region, axis-fit and circle-fit changes can add, drop or alter candidates; current fixtures do not isolate their triggering boundary cases. |
| 312:36 `-`→`+`; 312:48 `<`→`==`/`<=`; 326:31 `>`→`>=`; 327:33 `<`→`<=`; 333:45 `*`→`/`, 333:52 `-`→`+`/`/`, 333:63 `/`→`%`/`*`, 333:73 `*`→`+`/`/`; 335:29 `*`→`+`; 354:34 `<`→`==`/`<=`, 354:74 `<`→`<=`; 362:66 `<`→`<=`; 363:74 `>`→`>=`; 364:74 `<`→`<=` | **OPEN**: these through, coverage, grouping and duplicate-candidate predicates need exact endpoint, angular or near-coincident geometry cases. |
| 378:38 `+`→`*`/`-`; 379:31 `-`→`+`/`/`, 379:54 `<`→`==`/`<=`; 382:51 `>`→`==`/`>=`; 395:43 `>`→`>=`, 395:50 `||`→`&&`, 395:59 `>`→`==`/`>=`; 398:40 `-`→`+`/`/`; 418:75 `+`→`-`; 423:43 `-`→`+`; 432:61 `>`→`>=`; 433:25,434:25 `&&`→`||`; 439:63 `&&`→`||`, 439:94 `*`→`+`/`/`; 445:17 `*`→`+`/`/`, 445:46 `-`→`+`/`/`; 446:17 `/`→`%`; 447:29 `<`→`==`/`<=`; 466:30 `-`→`+`/`/` | **OPEN**: these coaxial-step, annulus and combined-bore predicates need separately varied offset, depth and shoulder evidence. |
| 505:57 `>`→`>=`; 546:31 `-`→`+`/`/`, 546:44 `<`→`==`/`<=`; 559:39 `<`→`<=`; 560:55 `>`→`>=`; 561:45 `>`→`>=`, 561:74 `-`→`+`; 562:45 `<`→`<=`, 562:74 `+`→`-`; 579:45,580:48 `==`→`!=`; 605:59 `*`→`/` | **OPEN**: these pocket floor, wall, dimension and confidence mutations need axis-boundary, asymmetric-floor or wall-evidence cases that distinguish the resulting candidate. |

The 92 OPEN survivors remain in scope for AC-R6.1: the candidate fields consumed by `audit.rs` and `model.rs` can
change fastener/motion axis matches or declared-hole reconciliation. `scad-checks/src/feature_discovery.rs` also
serializes the measured candidate fields. No production code changed.

Round 4, 2026-12-15 (Claude): cargo-mutants 27.1.0, release profile, `--in-place`, `--test-workspace=false`, `--lib`,
output `data/mutant-campaign/fd157` (41 positions: 85 mutants, 76 caught, 9 missed) and `fd157-r2` (261:27, 282:24:
6 mutants, 6 caught). Exact-name intersection of both `caught.txt` files with `fd-survivors-0ea6e47.txt`: 59 lines,
i.e. the two 91:33 mutants caught in round 3 plus **57 of the 92 OPEN survivors**. The 9 misses are the
boundary/equivalent/open rows below; the other 26 classified mutants were not re-run. Verdict consumers read
`kind`, `axis_point`, `axis_direction`, `diameter_mm`, `depth_mm` (audit.rs) and `through` (model.rs);
discover-features always returns PASS. New tests: `h4_circle_fit_reference_basis_and_degenerate_samples`,
`h4_discovery_needs_at_least_eight_mesh_faces`, `h4_vertex_only_contact_does_not_join_a_cylinder_region`,
`h4_short_arc_with_one_small_normal_eigenvalue_keeps_its_axis`, `h4_cone_and_elliptical_walls_are_not_cylinders`,
`h4_cylinder_group_keeps_faces_within_radial_tolerance`, `h4_confidence_scales_coverage_by_the_residual_margin`,
`h4_coverage_drops_near_duplicate_arc_angles`, `h4_middle_diameter_hole_does_not_hide_a_counterbore`,
`h4_very_small_coaxial_bore_still_forms_a_step`, `h4_tilted_small_bore_through_the_large_bore_centre_is_not_a_step`,
`h4_equal_depth_coaxial_walls_are_not_a_stepped_candidate`, `h4_shoulder_is_the_large_wall_end_inside_the_small_wall_span`,
`h4_shoulder_annulus_area_counts_only_axial_faces_in_the_ring`, `h4_partial_shoulder_annulus_is_judged_against_half_the_ring_area`,
`h4_shifted_stepped_bore_still_exits_both_faces`, `h4_floor_on_the_top_plane_is_not_a_pocket`,
`h4_pocket_walls_may_sit_within_micrometres_of_floor_and_top`, `h4_short_wall_on_an_offset_pocket_floor_is_not_counted`,
`h4_six_triangle_region_can_be_a_ninety_degree_candidate`, `h4_three_chord_group_bridged_by_long_chords_is_kept`.
No production code changed; no bug was found.

| Mutants from `fd-survivors-0ea6e47.txt` | Status and reason |
|---|---|
| 91:33 `<`→`<=`; 116:32 `<`→`==`; 164:17 `<`→`==`/`<=`; 172:61 `*`→`/`; 174:36 `+`→`*`; 174:67 `*`→`/`; 221:31 `+=`→`-=`; 230:41 `+`→`-`; 257:60 `>`→`==`; 261:27 `<`→`==`/`<=`; 268:26 `\|\|`→`&&`; 268:38 `>`→`==`; 268:47 `*`→`+`/`/`; 277:58 `*`→`+`/`/`; 277:67 `+`→`-`; 282:24 `<`→`==`/`<=`; 312:36 `-`→`+`; 312:48 `<`→`==`; 333:45 `*`→`/`; 333:52 `-`→`+`/`/`; 333:63 `/`→`%`/`*`; 333:73 `*`→`+`/`/`; 378:38 `+`→`-`; 379:31 `-`→`/`; 395:59 `>`→`==`; 398:40 `-`→`+`/`/`; 418:75 `+`→`-`; 423:43 `-`→`+`; 433:25, 434:25, 439:63 `&&`→`\|\|`; 439:94 `*`→`+`/`/`; 445:17 `*`→`+`/`/`; 445:46 `-`→`+`/`/`; 446:17 `/`→`%`; 447:29 `<`→`==`; 466:30 `-`→`+`/`/`; 546:31 `-`→`+`/`/`; 546:44 `<`→`==`; 561:74 `-`→`+`; 562:74 `+`→`-`; 579:45, 580:48 `==`→`!=` | **CAUGHT** (57): each exact name is in `fd157` or `fd157-r2` `caught.txt`. |
| 240:28 `<`→`<=`/`==` | **EQUIVALENT**: `cov + I` is SPD with eigenvalues ≥ 1 and entries ≤ N+1, so with partial pivoting every pivot is ≥ 1/(4(N+1))², above 1e-14 for regions under 10⁶ triangles; the break never fires in either form. |
| 327:33 `<`→`<=` | **EQUIVALENT**: the component was selected with `abs() > 1e-8`, so it is never 0. |
| 335:29 `*`→`+` | **EQUIVALENT**: after the mixed-sign `continue`, `inward` is 0 or `group.len()` (≥ 6), so `inward + 2 >= len` and `inward * 2 >= len` agree. |
| 378:38 `+`→`*` | **EQUIVALENT**: `skip(i)` adds only the pair (a, a), which the equal-diameter `continue` skips. |
| 382:51 `>`→`==`/`>=` | **EQUIVALENT**: `holes` is sorted by diameter and the pair already differs by ≥ 0.1, so `a < b` and all three comparisons are false. |
| 605:59 `*`→`/` | **EQUIVALENT**: `walls.min(4) - 3` is 0 or 1; 0/0.1 = 0 and 10.5 is capped to 0.6 like 0.6. |
| 268:19 `<`→`<=`/`==`; 354:34 `<`→`<=`/`==` | **BOUNDARY**: `diameter = 2 * radius` exactly, so the two radius/diameter checks reject the same candidates; the mutants differ only at radius exactly 0.25. |
| 116:32 `<=`; 257:60 `>=`; 268:38 `>=`; 285:50 `<=`; 312:48 `<=`; 326:31 `>=`; 354:74 `<=`; 362:66 `<=`; 363:74 `>=`; 364:74 `<=`; 379:54 `<=`; 395:43 `>=`; 395:59 `>=`; 432:61 `>=`; 447:29 `<=`; 505:57 `>=`; 546:44 `<=`; 559:39 `<=`; 560:55 `>=`; 561:45 `>=`; 562:45 `<=` | **BOUNDARY**: each differs only when a fitted float (pivot, axis dot, residual ratio, sign, angle gap, coverage, diameter/axis/offset/angle tolerance, annulus area, normal component, floor/wall offset) equals its threshold exactly. |
| 379:31 `-`→`+`; 379:54 `<`→`==` | **CAUGHT** 2026-12-15 by new test `h4_near_equal_diameter_skewed_walls_are_not_a_stepped_bore` (exact names in `data/mutant-campaign/m158-fd379` `caught.txt`; 379:54 `<=` missed there, boundary above). Fixture: 10 mm wall z 0..30 and 10.05 mm wall z 15..35 skewed 0.8°, appended first so the merge test measures the 0.14 mm offset about the skewed axis (≥ 0.1, kept apart) while the step test measures 0 about the 10 mm axis (≤ 0.05), plus a 3 mm² axial face with its centroid in the 5..5.025 mm ring at z 15. Main reports two holes and no step; both mutants add a stepped candidate. |

Round 4 result for this file: 59 caught (incl. 379 rerun), 8 equivalent, 25 boundary, 0 open.

## metrology/scan.rs, campaign part 2 (AC-R6.1)

Campaign commit: `50535cad129369de647ef1bb7b59301be0626484`, cargo-mutants 27.1.0, release profile. The campaign
reported 194 mutants: 141 caught, 41 missed, 12 unviable and 0 timeouts. `scan.rs` has the same SHA-256 at the
campaign commit and in this worktree (`81fea46f570ffee782db1998299e15bfc3c98a607ad7151ad1478974bbd79e4b`), so
the survivor line positions map directly to this tree.

New and strengthened tests in `crates/scad-checks/tests/scan_ingest.rs`:
`binary_stl_vertices_are_streamed_and_exact_duplicates_are_removed` now checks every distinct STL point, a
non-integral `f32` byte pattern and rejected non-finite vertex counts; `ply_float_properties_load_and_integer_coordinates_are_rejected`,
`ply_ascii_vertex_list_preserves_following_coordinate_indices`, `ply_rejects_missing_coordinate_properties`,
`xyz_counts_each_non_finite_point_without_dropping_finite_rows`,
`e57_accepts_unit_pose_with_all_quaternion_components_nonzero`, and
`e57_rejects_pose_quaternions_outside_unit_length` cover the scan branches that lacked observable assertions.
The duplicate PLY header cases now assert the duplicate-property/element diagnostic text. Tests also pin empty
warnings when PLY/XYZ inputs have no normals. No production code changed.

Current-main mutant verification used the full `scan.rs` mutation set with the focused `scan_ingest` test target,
release profile, `CARGO_BUILD_JOBS=4`, `RUST_TEST_THREADS=4`, and `--iterate` from the read-only campaign results.
The 41 survivors were all run; follow-up iterations re-ran the remaining line groups after tests were strengthened.
Across those runs cargo-mutants caught 31 of the original survivors. The final whole-file iteration tested the
10 remaining mutants: all 10 were still missed and are classified below. Combined with the original campaign,
the aggregate is 172 caught / 10 missed / 12 unviable / 0 timeout. No open mutant or possible bug remains.

| Survivor (campaign line:column) | Status and observable effect |
|---|---|
| 122:68 `*`→`+`, `*`→`/` in `load_stl_vertices` | report-only: changes only initial `Vec` reservation; `deviation::analyze` and `icp::align` read point length/values, not capacity, and the final scan values are unchanged. |
| 343:37 `\|\|`→`&&` in `sanitize_ascii_coordinates` | equivalent: only the `1e999` spelling skips pre-sanitization; `load_ply` later rejects the same non-finite point and increments the same counter. |
| 359:56 `>=`→`<` in `sanitize_ascii_coordinates` | equivalent: all recognized non-finite tokens are at least 3 bytes, and both branches replace them with a numeric zero. |
| 380:72 `+`→`*` in `sanitize_ascii_coordinates` | equivalent: the list-length cursor can shift one token, but the original non-finite coordinate still fails `load_ply`'s point-finiteness check and is counted/rejected. |
| 400:36 `+`→`-` in `check_unique_ply_names` | equivalent: with a duplicate CRLF property the duplicate is found before the end-header offset is used; without duplicates the PLY parser determines the same accept/reject outcome. |
| 435:13 delete `end_header` arm in `check_unique_ply_names` | equivalent: the checked header slice ends at `end_header`, so `break` and reaching the end of the loop have the same effect. |
| 477:27 `>`→`==`, `>`→`>=` in `validate_ascii_rows` | equivalent for verdict/exit: any underfilled row that the altered guard lets through is rejected by the PLY payload parser; overfilled rows still fail the token-count check. |
| 617:72 `>`→`>=` in `load_e57` | equivalent: the exact `1e-6` boundary cannot occur for `abs(norm_squared - 1.0)` in `f64`; representable differences near 1.0 are multiples of 2⁻⁵², while `1e-6` is not. |

Final full-file iteration: 10 tested, 0 caught, 10 missed; these 10 are the equivalent/report-only cases above. The
other 31 original survivors were caught by the new or strengthened tests. The campaign's 12 unviable mutants were
not survivors and were not retried. No possible bug was confirmed.

## cmd/variants.rs, campaign part 2

Campaign commit: `50535cad129369de647ef1bb7b59301be0626484`, cargo-mutants 27.1.0, release profile. Before adding
these tests, committed `variants.rs` matched the campaign source byte for byte, so the 68 entries in the campaign's
`missed.txt` map directly to this tree. Campaign totals: 109 caught, 68 missed, 2 unviable, 0 timeouts.

Focused current-tree cargo-mutants runs used disposable in-place copies, release profile, and the relevant unit or
integration test filter. Results (generated mutants: caught / missed / timeout / unviable): grid checks 17 (15 / 2 / 0 / 0);
LHS validation 13 (9 / 4 / 0 / 0); LHS arithmetic 26 (22 / 4 / 0 / 0); RNG 27 (24 / 3 / 0 / 0), plus shuffle fix
5 (3 / 2 / 0 / 0); model hash 19 (17 / 2 / 0 / 0); project guard 5 (3 / 2 / 0 / 0); quote boundary 8 (4 / 4 / 0 / 0);
verify approval 16 (10 / 6 / 0 / 0). Extra misses in focused runs were common `Variants::run` `CliOutput` field mutants,
outside the campaign survivor lines. Campaign survivors count as killed only when their exact mutation appears in
`caught.txt`. Correction (independent check, 2026-12-15): an earlier draft of this section claimed a whole-file run with 177 CAUGHT and 0 MISSED; that run used only the `cmd::variants::tests` filter and is not counted. Re-run on the Mac mini at merge commit `e473299`: cargo-mutants 27.1.0, release profile, `--in-place`, anchored `--re` on the 68 campaign survivor positions, tests `--bin scad-check --test variant_cascade_cli --test variants_cli`: 79 mutants tested, of the 68 campaign survivors 43 CAUGHT and 25 MISSED, 0 timeouts, 0 unviable. The 25 misses are exactly the EQUIVALENT, REPORT-ONLY and OPEN rows below.

Focused tests added: `h4_grid_accepts_each_json_literal_kind_and_rejects_compound_values`,
`h4_lhs_accepts_each_literal_kind_and_rejects_compound_values`,
`h4_integer_lhs_rejects_each_non_integer_endpoint_independently`,
`h4_lhs_rng_output_is_stable_for_a_fixed_seed`,
`h4_lhs_array_sampling_visits_each_equal_stratum_once`,
`h4_shuffle_uses_both_orders_for_two_items_across_fixed_seeds`,
`h4_model_hash_tracks_inputs_and_ignores_generated_or_approval_files`,
`h4_variants_requires_project_to_be_a_directory`, `h4_approval_quote_checks_the_minimum_length`,
`h4_usage_keeps_diagnostic_on_stderr_and_usage_exit_code`,
`h4_gate_failure_precedes_a_different_missing_requirement`, and CLI test
`h4_variant_approval_round_trip_waivers_tamper_and_refusals`.

| Mutant(s) from campaign `missed.txt` | Status and reason |
|---|---|
| 47:75, 47:57 `||`→`&&`; 47:49, 47:66 `==`→`!=` | **CAUGHT** by `h4_grid_accepts_each_json_literal_kind_and_rejects_compound_values`; each is in grid `caught.txt`. |
| 99:17 `||`→`&&` | **CAUGHT** by `h4_lhs_accepts_each_literal_kind_and_rejects_compound_values`, which rejects an empty array. |
| 101:30 delete `!`; 101:46/63/76 `||`→`&&`; 101:68/81 `==`→`!=` | **CAUGHT** by the LHS literal-kind test, which covers scalar kinds and compound values. |
| 112:48 `+`→`-`/`*`; 112:62 `/`→`%`/`*`; 113:38 `*`→`+`/`/` | **CAUGHT** by `h4_lhs_array_sampling_visits_each_equal_stratum_once` and `h4_lhs_rng_output_is_stable_for_a_fixed_seed`; each is in arithmetic `caught.txt`. |
| 113:86 `-`→`+`/`/` | **EQUIVALENT**: `unit` is in `[0,1)`, so `floor(unit * len)` is already at most `len - 1`; the clamp cannot change a valid item index. |
| 126:33/53 `||`→`&&` | **EQUIVALENT**: both endpoints are first parsed through `scad_core::num::finite`, so non-finite values cannot reach this predicate; finite reversed endpoints are separately rejected. |
| 133:30/43 `||`→`&&` | **CAUGHT** by `h4_integer_lhs_rejects_each_non_integer_endpoint_independently`; fractional min and max each fail separately. |
| 133:49 `>`→`==`/`>=` | **EQUIVALENT**: with integer endpoints and `min < max`, `ceil(min) == min` and `floor(max) == max`, so this comparison is false. |
| 170:16, 171:16 `^`→`|`/`&`; 170:21, 171:21 `>>`→`<<`; 172:11 `^`→`|`/`&`; 172:16 `>>`→`<<`; 175:9 `unit`→`0.0`; 179:5 `shuffle`→`()`, 180:39 `+`→`*` | **CAUGHT** by fixed-seed LHS output and two-item shuffle tests; all 12 are in the RNG and shuffle-fix `caught.txt` files. |
| 239:22 directory guard→`true` | **CAUGHT** by `h4_variants_requires_project_to_be_a_directory`; a file path returns USAGE with the directory diagnostic. |
| 320:17 `||`→`&&` | **NOT FAIL→PASS** (2026-12-15): only an INCONCLUSIVE run with a FAIL gate differs, and then the mutant returns INCONCLUSIVE instead of FAIL; a FAIL run still returns FAIL via the `else` branches and a PASS run returns the FAIL gate. The variant is never PASS, so it stays outside AC-R6.1; no test reaches that combination. |
| 334:89 `==`→`!=`; 354:23 delete `!`; 377:37/381:37 `==`→`!=`; 394:34 `==`→`!=`; 397:72 `+=`→`-=`/`*=` | **REPORT-ONLY**: these change measurement text, reason selection, summary counters, or `rejections_by_check`; `Variants::run` chooses bucket/verdict/exit from separate verdict and pass-count values. |
| 451:5 `model_hash`→empty/constant; 457:9 `visit`→`Ok(())`; 462:36/52 `==`→`!=`; 473:30 `==`→`!=`; 474:25 `||`→`&&`; 474:30 `==`→`!=` | **CAUGHT** by `h4_model_hash_tracks_inputs_and_ignores_generated_or_approval_files`; model edits change the digest while generated, approval, lock, and receipt-key files are excluded. All eight appear in model-hash `caught.txt`. |
| 513:37 `<`→`==`/`<=` | **CAUGHT** by `h4_approval_quote_checks_the_minimum_length`; the minimum succeeds and one character less returns USAGE. |
| 538:30 `<`→`<=` | **REPORT-ONLY**: changes only exact-expiry wording; `approve_variant` returns the same verdict and exit class. |
| 601:17 delete FAIL arm | **CAUGHT** (2026-12-15) by `h4_approve_variant_rerun_fail_exit_class`: a PASS candidate whose rerun fails must exit 3. |
| 602:17 delete INCONCLUSIVE arm | **NOT FAIL→PASS**: approval is still refused and nothing is written; only the exit class changes from 5 to 2. No fixture makes a PASS candidate rerun INCONCLUSIVE. |
| 633:25 `!=`→`==`; 634:17 `&&`→`||`; 634:32 `!=`→`==` | **REPORT-ONLY**: changes the blocking requirement/detail text; `approve_variant` selects the exit class from `gate_verdict`, not the diagnostic row. |
| 642:17 delete FAIL arm; 643:17 delete INCONCLUSIVE arm | **NOT FAIL→PASS**: approval is still refused and nothing is written; only the exit class changes from 3/5 to 2. The round trip now reaches this gate after a PASS rerun (waiver expired between exploration and approval, exit 2 for an unverified row), but no fixture yields a FAIL or INCONCLUSIVE gate with a PASS rerun. |
| 698:39 `&&`→`||` | **REPORT-ONLY**: changes only serialized `variant_approval.waivers`; `verify_approved` and command exit handling do not read it. |
| 826:43 delete `!`; 827:37 `!=`→`==` | **REPORT-ONLY**: changes keys shown in the verdict-difference diagnostic; the outer `verdicts != approved["verdicts"]` check and its exit code stay the same. |
| 867:9 delete `stderr` field | **CAUGHT** by `h4_usage_keeps_diagnostic_on_stderr_and_usage_exit_code`; it checks the USAGE diagnostic on stderr and exit code 4. |

No real bug was confirmed. Update 2026-12-15 (independent cargo-mutants run on the mini, tests `variant_cascade_cli`
and `variants_cli`): 601:17 is caught; 320:17, 602:17, 642:17 and 643:17 are still missed and are recorded as not
FAIL→PASS for the reasons in the rows above. No production code was changed.
