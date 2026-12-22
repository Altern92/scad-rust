# H4 v2.1.0 survivors: `motion_sweep.rs`

Run: Mac mini, main `ab2ff99`, cargo-mutants 27.1.0, `h4_mutants.sh` + `h4_rerun_missed.sh`.

| File | cargo-mutants caught / missed / unviable / timeout | Killed by existing suite | Killed by new test | Equivalent | Open | Defects |
|---|---:|---:|---:|---:|---:|---:|
| `motion_sweep.rs` | 183 / 80 / 8 / 0 | 18 | 2 | 41 | 19 | 0 |

Counts read from the campaign's four `mutants.out` files and `motion_sweep.rerun.txt`; rerun has 18 `KILLED` and 62 `SURVIVED` records.

| Mutant (ab2ff99 line:col) | Status |
|---|---|
| 1885:31 `>`→`>=`; 1886:27 `>`→`>=`; 1907:18 `<`→`<=` | EQUIVALENT (boundary): only exact overlap-volume or clearance-margin thresholds change. |
| 1888:51 `*`→`+`/`/`; 1888:60 `/`→`%`/`*`; 1894:22 `<`→`<=`; 1901:25 delete `-` | EQUIVALENT (report-only): alter swallowed percentage, tie-selected worst pair, or reported worst clearance; verdict inputs remain unchanged. |
| 2012:11 `>`→`>=` | EQUIVALENT (boundary): equal endpoints swap to the same values. |
| 2024:21 `-`→`+`; 2025:36 `>`→`>=`; 2041:17, 2043:12, 2044:13 `||`→`&&`; 2045:40 `>`→`>=`; 2068:48 `>`→`==`/`>=` | EQUIVALENT (usage-only): change only sampling/stops input acceptance at validation limits. |
| 2068:66 `+`→`*`; 2076:56 `-`→`+`; 2086:24 `-`→`+`; 2086:39 `-`→`/`; 2088:34 `+`→`*`; 2088:40 `*`→`+` | OPEN: can change sample count, sample positions, or refinement bounds and miss a narrow contact. |
| 2089:16 `>`→`>=` | EQUIVALENT (boundary): both skip refinement at zero interval width. |
| 2104:43 `==`→`!=`; 2108:21 `||`→`&&` | OPEN: can change continuous-pair detection or symmetry tolerance used by the periodicity shortcut. |
| 2114:48 `&&`→`||`; 2114:43 `-`→`+`/`/` | OPEN: can shortcut a periodic sweep without covering the full range. |
| 2114:38 `<`→`<=` | EQUIVALENT (speed only): period equal to range still sweeps the full range. |
| 2131:32 `-`→`+`; 2131:38 `/`→`%`/`*`; 2134:50 `-`→`+`/`/` | OPEN: can weaken the pitch-deviation safety bound for the periodicity shortcut. |
| 2136:23 `<`→`<=` | EQUIVALENT (boundary): zero margin permits the shortcut only with zero symmetry deviation. |
| 2136:52 `<`→`<=` | OPEN: equality can authorize a shortcut at the measured safety margin. |
| 2142:25 `+`→`-`/`*` | OPEN: changes the accepted periodic sweep endpoint. |
| 2168:27 `+=`→`-=`/`*=`; 2188:35 `+=`→`-=` | EQUIVALENT (report-only): sampled-pair count changes; pair indices still drive checks. |
| 2208:41 `>`→`<`; 2208:52 `==`→`!=` | EQUIVALENT (stricter): any positive-required sampled contact they can suppress from `ccd_failures` is still caught by sampled `violations`; clashes remain independently recorded. |
| 2214:63 `==`→`!=` | EQUIVALENT (report-only): permits duplicate continuous-failure entries; the failure vector remains nonempty. |
| 2231:25, 2234:22 `>`→`>=` | EQUIVALENT (report-only): only changes printing of zero-count summary lines. |
| 2274:28 `<`→`<=`; 2301:25 `<`→`<=`; 2301:46 `-`→`+`; 2302:77 `>`→`>=` | EQUIVALENT (stricter): can only add INCONCLUSIVE/FAIL at equality or a tighter clearance boundary. |
| 2320:34 `||`→`&&` | KILLED by new test `h4_touching_stop_counts_as_engaged_without_clash`: with a 0.03 mm gap and 0.01 mm probe, mutant reports missing stop (FAIL); original passes. |
| 2366:32 `<`→`==`/`>`/`<=`; 2366:38 `||`→`&&`; 2366:41 delete `!`; 2386:34 `>=`→`<` | EQUIVALENT (report-only): change serialized clearance/null or record measurement, not verdict selection. |
| 2375:9 `||`→`&&` | KILLED by new test `h4_stop_failure_keeps_unresolved_motion_at_fail`: mutant downgrades a stop FAIL plus unresolved interval to INCONCLUSIVE; original remains FAIL. |
| 2663:35 `==`→`!=` | EQUIVALENT: the pushed record must still be INCONCLUSIVE for the hash-missing downgrade. |
| 2734:13 delete `json` field | EQUIVALENT (report-only): removes records from failed `Outcome` JSON, leaving verdict/exit unchanged. |

The new-test mutant proofs were run individually: each mutated test failed, then the reverse patch restored production code and the test passed. Also added the unresolved-only control case; no real defect was found. Other OPEN mutants remain untested because no focused regression input was established in this pass.

STATUS: DONE
