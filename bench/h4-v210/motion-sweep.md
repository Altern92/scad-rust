# H4 v2.1.0 survivors: `motion_sweep.rs`

Run: Mac mini, main `ab2ff99`, cargo-mutants 27.1.0, `h4_mutants.sh` + `h4_rerun_missed.sh`.

| File | cargo-mutants caught / missed / unviable / timeout | Killed by existing suite | Killed by new test | Equivalent | Open | Defects |
|---|---:|---:|---:|---:|---:|---:|
| `motion_sweep.rs` | 183 / 80 / 8 / 0 | 18 | 17 | 45 | 0 | 0 |

Counts read from the campaign's four `mutants.out` files and `motion_sweep.rerun.txt`; rerun has 18 `KILLED` and 62 `SURVIVED` records.

| Mutant (ab2ff99 line:col) | Status |
|---|---|
| 1885:31 `>`→`>=`; 1886:27 `>`→`>=`; 1907:18 `<`→`<=` | equivalent (boundary): only exact overlap-volume or clearance-margin thresholds change. |
| 1888:51 `*`→`+`/`/`; 1888:60 `/`→`%`/`*`; 1901:25 delete `-` | equivalent (report-only): alter the swallowed percentage or the reported worst clearance of a pose that already clashes; the clash itself still decides the verdict. |
| 1894:22 `<`→`<=` | equivalent (boundary): only an exact margin tie selects another worst pair. |
| 2012:11 `>`→`>=` | equivalent (boundary): equal endpoints swap to the same values. |
| 2024:21 `-`→`+` | killed by `h4_a_range_far_from_zero_is_not_a_step_count_error` (PASS → USAGE on `[1000000,1000001]`). |
| 2041:17, 2043:12, 2044:13 `\|\|`→`&&` | killed by `h4_stops_with_empty_ends_is_usage`, `h4_stops_without_ends_is_usage`, `h4_stops_with_zero_within_is_usage`: without the gate the stop check is skipped. |
| 2025:36 `>`→`>=`; 2045:40 `>`→`>=`; 2068:48 `>`→`==`/`>=`; 2068:66 `+`→`*` | equivalent (usage-only): differ only when the step count sits exactly at `MAX_SWEEP_STEPS`, and then only between USAGE and accepted. |
| 2076:56 `-`→`+` | killed by `h4_samples_reach_the_high_end_when_the_closest_approach_is_at_the_low_end`, whose step went from 5 to 1: at 5 the refinement window covered the whole range and the test could not fail. FAIL → PASS. |
| 2086:24 `-`→`+`; 2086:39 `-`→`/`; 2088:34 `+`→`*`; 2088:40 `*`→`+` | killed by `h4_refinement_window_reaches_two_steps_past_the_worst_sample` and `h4_refinement_window_is_sized_by_the_range_width_not_its_ends`: FAIL → INCONCLUSIVE. |
| 2089:16 `>`→`>=` | equivalent (boundary): both skip refinement at zero interval width. |
| 2104:43 `==`→`!=` | equivalent: only picks the symmetry tolerance (1e-10 or 0.01 mm); the gate at 2136 (`pitches * deviation < margin`) applies either way. |
| 2108:21 `\|\|`→`&&` | same reason for the verdict; killed on the report line by `h4_slightly_asymmetric_gear_gets_no_shortcut`. |
| 2114:48 `&&`→`\|\|`; 2114:43 `-`→`+`/`/` | killed by `h4_range_shorter_than_a_tooth_pitch_is_not_widened_from_zero` and `..._from_a_full_turn`: PASS → FAIL, the sweep leaves the declared range. |
| 2114:38 `<`→`<=` | equivalent (speed only): period equal to range still sweeps the full range. |
| 2131:32 `-`→`+`; 2131:38 `/`→`%`/`*`; 2134:50 `-`→`/` | equivalent (speed only): the shortcut needs revolute drivers, so a continuous pair holds the deviation to 1e-10 mm; the gate can flip only for a margin of that order. |
| 2134:50 `-`→`+` | equivalent: the shortcut requires `!clearance_requires_full_range`, so `required` is 0. |
| 2136:23 `<`→`<=` | equivalent (speed only): takes the shortcut at margin 0, common for a declared contact in touch, for a deviation of at most 1e-10 mm. |
| 2136:52 `<`→`<=` | equivalent (speed only): equality needs margin 0 with deviation 0, an exactly periodic scene. |
| 2142:25 `+`→`-`/`*` | report-only (`hi` is read only for `swept_deg`); killed there by `h4_gear_shortcut_records_the_swept_period`. |
| 2168:27 `+=`→`-=`/`*=`; 2188:35 `+=`→`-=` | equivalent for the verdict; but 2168:27 `*=` makes the record of a mixed motion claim certified intervals for a sampled pair (not covered by a test). |
| 2208:41 `>`→`<`; 2208:52 `==`→`!=` | equivalent (stricter): any positive-required sampled contact they can suppress from `ccd_failures` is still caught by sampled `violations`; clashes remain independently recorded. |
| 2214:63 `==`→`!=` | equivalent (report-only): permits duplicate continuous-failure entries; the failure vector remains nonempty. |
| 2231:25, 2234:22 `>`→`>=` | equivalent (report-only): only changes printing of zero-count summary lines. |
| 2274:28 `<`→`<=`; 2301:25 `<`→`<=`; 2301:46 `-`→`+`; 2302:77 `>`→`>=` | equivalent (stricter): can only add INCONCLUSIVE/FAIL at equality or a tighter clearance boundary. |
| 2320:34 `||`→`&&` | killed by new test `h4_touching_stop_counts_as_engaged_without_clash`: with a 0.03 mm gap and 0.01 mm probe, mutant reports missing stop (FAIL); original passes. |
| 2366:32 `<`→`==`/`>`/`<=`; 2366:38 `||`→`&&`; 2366:41 delete `!`; 2386:34 `>=`→`<` | equivalent (report-only): change serialized clearance/null or record measurement, not verdict selection. |
| 2375:9 `||`→`&&` | killed by new test `h4_stop_failure_keeps_unresolved_motion_at_fail`: mutant downgrades a stop FAIL plus unresolved interval to INCONCLUSIVE; original remains FAIL. |
| 2663:35 `==`→`!=` | equivalent: the pushed record must still be INCONCLUSIVE for the hash-missing downgrade. |
| 2734:13 delete `json` field | equivalent (report-only): removes records from failed `Outcome` JSON, leaving verdict/exit unchanged. |

Triage corrected on 2026-12-23 after an independent audit of the labels. Every kill above was re-run with the
mutant's diff applied to this tree.
