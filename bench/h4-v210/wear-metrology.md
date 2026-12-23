# H4 v2.1.0 survivors: wear and metrology

Run: Mac mini, main `ab2ff99`, cargo-mutants 27.1.0, `h4_mutants.sh` + `h4_rerun_missed.sh`; survivor lists/diffs: `/Volumes/SSD_1TB/Github/Claude_Code_SCAD_Skill/data/mutant-campaign-v210/`.

| File | cargo-mutants caught / missed / unviable / timeout | Killed by existing suite | Killed by new test | Equivalent | Open |
|---|---:|---:|---:|---:|---:|
| wear.rs | 115 / 20 / 11 / 0 | 2 | 3 | 15 | 0 |
| metrology/icp.rs | 63 / 7 / 4 / 0 | 0 | 0 | 7 | 0 |
| metrology/flatness.rs | 47 / 11 / 1 / 0 | 0 | 0 | 11 | 0 |

New test: `wear::tests::h4_test_temperature_window_is_open_at_ten_degrees`. Applying `wear.rs:376:49 >→>=` with `patch -p0` made this single test fail at exactly 10 C; reversing that mutant made it pass.

| Mutant (ab2ff99 line:col) | Status |
|---|---|
| wear.rs 350:38 `&&`→`||` | equivalent (usage-only): budget requirement is relaxed here, but `judge_item` validation still rejects a wear-factor item lacking its budget. |
| wear.rs 376:49 `>`→`>=` | killed by new test (exactly 10 C is PASS; just over is INCONCLUSIVE). |
| wear.rs 384:45 `>`→`>=` | equivalent (boundary): only an exact 10 C wear-factor test-temperature difference becomes INCONCLUSIVE. |
| wear.rs 423:60 `&&`→`||` | equivalent (report-only): adds the assumed-temperature note to more records, without changing verdict. |
| wear.rs 428:76 `==`→`!=` | equivalent (dead code): `record::push` fails only for a PASS record with an unhashed geometry or an empirical bound claimed as bounded; wear records have neither. |
| wear.rs 437:39 `&&`→`\|\|` | killed by `h4_pom_above_the_igus_pv_limit_is_not_judged_by_the_igus_row` (INCONCLUSIVE → FAIL, citing the wrong material's limit). |
| wear.rs 515:21 `&&`→`||` | equivalent: unrelated rows may enter the sampled set, but a counterface mismatch is rejected as INCONCLUSIVE before this set can pass an item. |
| wear.rs 540:15 `<`→`<=`, 540:37 `>`→`>=` | equivalent (boundary): only exact tested-PV window endpoints differ; they can only add INCONCLUSIVE. |
| wear.rs 560:55 `<`→`<=`, 560:75 `>`→`==` / `>=` | equivalent (boundary): only exact tested speed/pressure endpoints change to INCONCLUSIVE. |
| wear.rs 637:77 `*`→`/` | equivalent: the exact-row tolerance is evaluated only within the tested PV window, where `pv.abs().max(1.0)` is 1. |
| wear.rs 643:49 `>`→`>=` | equivalent: equality is selected by the exact-row branch before bracketing. |
| wear.rs 663:36 `>`→`>=` | equivalent (boundary): only exact equality with the declared maximum wear changes to FAIL. |
| wear.rs 802:41 `&&`→`||` | equivalent (usage-only): the run-level budget check is relaxed, but `judge_item` still returns a usage error for the missing budget. |
| wear.rs 822:30 `\|=`→`&=` | equivalent: `apply_readback` evaluates `downgraded(records)` itself. |
| wear.rs 825:21 delete INCONCLUSIVE match arm | exit code unchanged (the readback still gives 5); killed on the reason by `h4_mixed_pass_and_inconclusive_keeps_the_wear_reason`. |
| icp.rs 135:60 `<`→`<=` | equivalent (boundary): only equal-RMS multistart ties select a different pose; RMS and verdict remain unchanged. |
| icp.rs 172:57 `<`→`<=` | equivalent (boundary): only an exactly thresholded singular direction changes inclusion; no verdict/exit is computed here. |
| icp.rs 194:22, 194:55 `<`→`<=` | equivalent (boundary): only exact convergence thresholds alter the reported iteration count. |
| icp.rs 214:44 `>`→`>=` | equivalent (boundary): `weak_direction` feeds the registration verdict, but only an exact condition number differs and it can only add INCONCLUSIVE. |
| icp.rs 216:63 `/`→`%` / `*` | equivalent (report-only): changes the reported weakest twist components, not registration verdict or exit. |
| flatness.rs 47:29 `+=`→`-=` / `*=`, 47:37 `/`→`%` / `*` | equivalent: `mean` only places the frame in which the hull is built; the hull's vertex set does not depend on it and widths use the untouched points. |
| flatness.rs 105:34 `*`→`+` | equivalent: see 168:55. |
| flatness.rs 112:36 `\|\|`→`&&` | equivalent: a degenerate face still returns an error two lines later (non-finite normal); only the message differs. |
| flatness.rs 144:20 `+`→`*` | equivalent: adds the pair (i, i), whose zero cross product is skipped at 149. |
| flatness.rs 155:19 `>`→`>=` | equivalent (boundary): only equal edge offsets flip the normal; width and contact-plane separation are unchanged. |
| flatness.rs 168:55 `&&`→`\|\|`, 171:17 `&&`→`\|\|`, 172:29 `\|\|`→`&&` | equivalent: they admit more candidates, but each candidate's width is the full width of the hull in its direction, so none can be below the minimum zone. |
