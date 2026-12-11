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
