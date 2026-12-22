# H4 v2.1.0 survivors: `motion_sweep.rs`

Run: Mac mini, main `ab2ff99`, cargo-mutants 27.1.0, `h4_mutants.sh` + `h4_rerun_missed.sh`.

| File | cargo-mutants caught / missed / unviable / timeout | Killed by existing suite | Killed by new test | Equivalent | Open | Defects |
|---|---:|---:|---:|---:|---:|---:|
| `motion_sweep.rs` | 183 / 80 / 8 / 0 | 18 | 0 | 40 | 22 | 0 |

Campaign counts are carried forward from the prior report; the campaign files were not reopened to re-verify them.

| Mutant (ab2ff99 line:col) | Status |
|---|---|
| 1885:31 `>`→`>=`; 1886:27 `>`→`>=`; 1907:18 `<`→`<=` | EQUIVALENT (boundary): only exact overlap-volume or clearance-margin thresholds change. |
| 1888:51 `*`→`+`/`/`; 1888:60 `/`→`%`/`*`; 1894:22 `<`→`<=`; 1901:25 delete `-` | EQUIVALENT (report-only): alter swallowed percentage, tie-selected worst pair, or the reported worst clearance; clash and violation collections still determine the verdict. |
| 2012:11 `>`→`>=` | EQUIVALENT: equal range endpoints swap to the same values. |
| 2024:21 `-`→`+`; 2025:36 `>`→`>=`; 2041:17, 2043:12, 2044:13 `||`→`&&`; 2045:40 `>`→`>=`; 2068:48 `>`→`==`/`>=` | EQUIVALENT (usage-only): only changes acceptance or rejection of sampling/stops input at validation limits. |
| 2068:66 `+`→`*`; 2076:56 `-`→`+`; 2086:24 `-`→`+`; 2086:39 `-`→`/`; 2088:34 `+`→`*`; 2088:40 `*`→`+` | OPEN: change sample count, sample positions, or refinement bounds and could miss a narrow contact. |
| 2089:16 `>`→`>=` | EQUIVALENT (boundary): both forms skip refinement when the interval has zero width. |
| 2104:43 `==`→`!=`; 2108:21 `||`→`&&` | OPEN: change continuous-pair detection and the symmetry tolerance used by the periodicity shortcut. |
| 2114:48 `&&`→`||`; 2114:43 `-`→`+`/`/` | OPEN: can admit a periodicity shortcut that does not cover the full required range. |
| 2114:38 `<`→`<=` | EQUIVALENT (speed only): when period equals range, the shortcut still sweeps the full range. |
| 2131:32 `-`→`+`; 2131:38 `/`→`%`/`*`; 2134:50 `-`→`+`/`/` | OPEN: change the pitch-deviation safety bound for the periodicity shortcut. |
| 2136:23 `<`→`<=` | EQUIVALENT (boundary): an exact zero margin can only take the shortcut with zero symmetry deviation, which repeats the same geometry. |
| 2136:52 `<`→`<=` | OPEN: equality can authorize a shortcut at the exact measured safety margin. |
| 2142:25 `+`→`-`/`*` | OPEN: changes the accepted periodic sweep endpoint. |
| 2168:27 `+=`→`-=`/`*=`; 2188:35 `+=`→`-=` | EQUIVALENT (report-only): only the sampled-pair count changes (wrapping in release); pair indices still drive clearance checks. |
| 2208:41 `>`→`<`; 2208:52 `==`→`!=` | OPEN: can suppress or misattribute a continuous clearance failure; `h4_continuous_clearance_violation_fails_at_first_contact` covers a measured continuous FAIL, but the campaign diffs were not applied here. |
| 2214:63 `==`→`!=` | EQUIVALENT (report-only): only permits duplicate continuous-failure entries; the failure vector remains nonempty. |
| 2231:25, 2234:22 `>`→`>=` | EQUIVALENT (report-only): changes only whether a zero-count summary line is printed. |
| 2274:28 `<`→`<=`; 2301:25 `<`→`<=`; 2301:46 `-`→`+`; 2302:77 `>`→`>=` | EQUIVALENT (stricter): can only add INCONCLUSIVE/FAIL outcomes at equality or a tighter clearance boundary. |
| 2320:34 `||`→`&&` | EQUIVALENT (stricter): a clear pose within 0.05 mm of an end stop becomes a missing-stop FAIL; a clash still engages the stop. |
| 2366:32 `<`→`==`/`>`/`<=`; 2366:38 `||`→`&&`; 2366:41 delete `!`; 2386:34 `>=`→`<` | EQUIVALENT (report-only): change the serialized clearance value/null or record measurement, not verdict selection. |
| 2375:9 `||`→`&&` | OPEN: changes unresolved-only status to CHECKED, so the record can become PASS; covered by `h4_unresolved_continuous_interval_is_not_reported_as_checked`, but the campaign diff was not applied here. |
| 2663:35 `==`→`!=` | EQUIVALENT: the second conjunct still requires the pushed record verdict to be INCONCLUSIVE, so the hash-missing downgrade is unchanged. |
| 2734:13 delete `json` field | EQUIVALENT (report-only): removes records from the failed `Outcome` JSON but leaves the verdict and exit unchanged. |

Added `h4_unresolved_continuous_interval_is_not_reported_as_checked`, `h4_touching_stop_counts_as_engaged_without_clash`, and `h4_continuous_clearance_violation_fails_at_first_contact`. They pass on the unmutated code and each includes a control case. The survivor diffs could not be applied or run here because the task forbids opening the hidden benchmark directory; therefore no mutant is counted as killed by a new test. The clearance case exercises a continuous FAIL, while the two verdict/status cases guard the review's explicit examples. No defect was confirmed.
