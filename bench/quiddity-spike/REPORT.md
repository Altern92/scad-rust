# Quiddity feature recognition spike (v1.5)

## Method and results

`run.sh` generated 24 OCCT STEP blocks (one to four through-holes; 3–7 mm diameters), invoked quiddity 0.7.1-rc.1, matched diameter and axis point within 0.01 mm, and compared the analytic truth volume with `scad-check import-step`'s OCCT volume. Times are per quiddity invocation. The volume column is OCCT versus analytic truth: quiddity does not emit a body volume in its recognition JSON, so a quiddity-versus-GVP volume error was unavailable.

The PMI reader was run on every NIST STEP file. Its JSON returns aggregate `dimensional_sizes` and `dimensional_locations`, but not the individual callout type/value/axis association. Consequently **zero NIST files have usable hole count/diameter/axis truth from the current reader interface**; all NIST hole scores are unscored. NIST recognition outputs are still included below; one file that quiddity rejected is retained as a failure row.

## Per-file measurements

| File | Truth holes | Predicted | TP | FP | FN | OCCT vs truth volume rel. error | Time (s) | Status |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| generated_01.step | 2 | 2 | 2 | 0 | 0 | 0.00000708 | 0.02 | OK |
| generated_02.step | 3 | 3 | 3 | 0 | 0 | 0.00001360 | 0.03 | OK |
| generated_03.step | 4 | 4 | 4 | 0 | 0 | 0.00002287 | 0.04 | OK |
| generated_04.step | 1 | 1 | 1 | 0 | 0 | 0.00000630 | 0.01 | OK |
| generated_05.step | 2 | 2 | 2 | 0 | 0 | 0.00000527 | 0.04 | OK |
| generated_06.step | 3 | 3 | 3 | 0 | 0 | 0.00001073 | 0.02 | OK |
| generated_07.step | 4 | 4 | 4 | 0 | 0 | 0.00001846 | 0.03 | OK |
| generated_08.step | 1 | 1 | 1 | 0 | 0 | 0.00000530 | 0.01 | OK |
| generated_09.step | 2 | 2 | 2 | 0 | 0 | 0.00001303 | 0.01 | OK |
| generated_10.step | 3 | 3 | 3 | 0 | 0 | 0.00000795 | 0.01 | OK |
| generated_11.step | 4 | 4 | 4 | 0 | 0 | 0.00001447 | 0.03 | OK |
| generated_12.step | 1 | 1 | 1 | 0 | 0 | 0.00000438 | 0.01 | OK |
| generated_13.step | 2 | 2 | 2 | 0 | 0 | 0.00001087 | 0.02 | OK |
| generated_14.step | 3 | 3 | 3 | 0 | 0 | 0.00002024 | 0.02 | OK |
| generated_15.step | 4 | 4 | 4 | 0 | 0 | 0.00001067 | 0.02 | OK |
| generated_16.step | 1 | 1 | 1 | 0 | 0 | 0.00000350 | 0.01 | OK |
| generated_17.step | 2 | 2 | 2 | 0 | 0 | 0.00000892 | 0.02 | OK |
| generated_18.step | 3 | 3 | 3 | 0 | 0 | 0.00001672 | 0.02 | OK |
| generated_19.step | 4 | 4 | 4 | 0 | 0 | 0.00002799 | 0.04 | OK |
| generated_20.step | 1 | 1 | 1 | 0 | 0 | 0.00000262 | 0.01 | OK |
| generated_21.step | 2 | 2 | 2 | 0 | 0 | 0.00000708 | 0.02 | OK |
| generated_22.step | 3 | 3 | 3 | 0 | 0 | 0.00001360 | 0.03 | OK |
| generated_23.step | 4 | 4 | 4 | 0 | 0 | 0.00002287 | 0.03 | OK |
| generated_24.step | 1 | 1 | 1 | 0 | 0 | 0.00000630 | 0.01 | OK |
| nist_ctc_01_asme1_rd.stp | NA | 10 | NA | NA | NA | NA | 0.57 | NO_HOLE_PMI_TRUTH |
| nist_ctc_02_asme1_rc.stp | NA | 85 | NA | NA | NA | NA | 9.39 | NO_HOLE_PMI_TRUTH |
| nist_ctc_03_asme1_rc.stp | NA | 15 | NA | NA | NA | NA | 0.29 | NO_HOLE_PMI_TRUTH |
| nist_ctc_04_asme1_rd.stp | NA | 56 | NA | NA | NA | NA | 0.88 | NO_HOLE_PMI_TRUTH |
| nist_ctc_05_asme1_rd.stp | NA | 21 | NA | NA | NA | NA | 0.75 | NO_HOLE_PMI_TRUTH |
| nist_ftc_06_asme1_rd.stp | NA | 12 | NA | NA | NA | NA | 0.56 | NO_HOLE_PMI_TRUTH |
| nist_ftc_07_asme1_rd.stp | NA | 23 | NA | NA | NA | NA | 0.63 | NO_HOLE_PMI_TRUTH |
| nist_ftc_08_asme1_rc.stp | NA | 21 | NA | NA | NA | NA | 1.01 | NO_HOLE_PMI_TRUTH |
| nist_ftc_09_asme1_rd.stp | NA | 30 | NA | NA | NA | NA | 1.00 | NO_HOLE_PMI_TRUTH |
| nist_ftc_10_asme1_rb.stp | NA | 30 | NA | NA | NA | NA | 0.48 | NO_HOLE_PMI_TRUTH |
| nist_ftc_11_asme1_rb.stp | NA | 1 | NA | NA | NA | NA | 0.05 | NO_HOLE_PMI_TRUTH |
| nist_ctc_01_asme1_ap203.stp | NA | 10 | NA | NA | NA | NA | 0.46 | NO_HOLE_PMI_TRUTH |
| nist_ctc_02_asme1_ap203.stp | NA | 85 | NA | NA | NA | NA | 4.62 | NO_HOLE_PMI_TRUTH |
| nist_ctc_03_asme1_ap203.stp | NA | 15 | NA | NA | NA | NA | 0.26 | NO_HOLE_PMI_TRUTH |
| nist_ctc_04_asme1_ap203.stp | NA | 56 | NA | NA | NA | NA | 0.47 | NO_HOLE_PMI_TRUTH |
| nist_ctc_05_asme1_ap203.stp | NA | 21 | NA | NA | NA | NA | 0.46 | NO_HOLE_PMI_TRUTH |
| nist_ctc_01_asme1_ap242-e1.stp | NA | 10 | NA | NA | NA | NA | 0.21 | NO_HOLE_PMI_TRUTH |
| nist_ctc_02_asme1_ap242-e2.stp | NA | 85 | NA | NA | NA | NA | 2.80 | NO_HOLE_PMI_TRUTH |
| nist_ctc_03_asme1_ap242-e2.stp | NA | 15 | NA | NA | NA | NA | 0.12 | NO_HOLE_PMI_TRUTH |
| nist_ctc_04_asme1_ap242-e1.stp | NA | 56 | NA | NA | NA | NA | 0.53 | NO_HOLE_PMI_TRUTH |
| nist_ctc_05_asme1_ap242-e1.stp | NA | 21 | NA | NA | NA | NA | 0.45 | NO_HOLE_PMI_TRUTH |
| nist_ftc_06_asme1_ap242-e2.stp | NA | 12 | NA | NA | NA | NA | 0.45 | NO_HOLE_PMI_TRUTH |
| nist_ftc_07_asme1_ap242-e2.stp | NA | 23 | NA | NA | NA | NA | 0.51 | NO_HOLE_PMI_TRUTH |
| nist_ftc_08_asme1_ap242-e1-tg.stp | NA |  |  |  |  |  | 0.07 | CRASH |
| nist_ftc_08_asme1_ap242-e2.stp | NA | 21 | NA | NA | NA | NA | 0.57 | NO_HOLE_PMI_TRUTH |
| nist_ftc_09_asme1_ap242-e1.stp | NA | 30 | NA | NA | NA | NA | 0.62 | NO_HOLE_PMI_TRUTH |
| nist_ftc_10_asme1_ap242-e2.stp | NA | 30 | NA | NA | NA | NA | 0.54 | NO_HOLE_PMI_TRUTH |
| nist_ftc_11_asme1_ap242-e2.stp | NA | 1 | NA | NA | NA | NA | 0.15 | NO_HOLE_PMI_TRUTH |
| nist_stc_06_asme1_ap242-e3.stp | NA | 12 | NA | NA | NA | NA | 0.38 | NO_HOLE_PMI_TRUTH |
| nist_stc_07_asme1_ap242-e3.stp | NA | 23 | NA | NA | NA | NA | 0.35 | NO_HOLE_PMI_TRUTH |
| nist_stc_08_asme1_ap242-e3.stp | NA | 21 | NA | NA | NA | NA | 0.57 | NO_HOLE_PMI_TRUTH |
| nist_stc_09_asme1_ap242-e3.stp | NA | 30 | NA | NA | NA | NA | 0.68 | NO_HOLE_PMI_TRUTH |
| nist_stc_10_asme1_ap242-e2.stp | NA | 30 | NA | NA | NA | NA | 0.62 | NO_HOLE_PMI_TRUTH |

## NIST PMI reader summary

Aggregate counts are evidence that semantic dimensions exist, not hole truth. `SUMMARY_ONLY` rows cannot be scored for hole recognition.

| File | Dimensional sizes | Dimensional locations | PMI status |
|---|---:|---:|---|
| nist_ctc_01_asme1_rd.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ctc_02_asme1_rc.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ctc_03_asme1_rc.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ctc_04_asme1_rd.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ctc_05_asme1_rd.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ftc_06_asme1_rd.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ftc_07_asme1_rd.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ftc_08_asme1_rc.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ftc_09_asme1_rd.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ftc_10_asme1_rb.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ftc_11_asme1_rb.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ctc_01_asme1_ap203.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ctc_02_asme1_ap203.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ctc_03_asme1_ap203.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ctc_04_asme1_ap203.stp | NA | NA | PMI_PARSE_FAILURE |
| nist_ctc_05_asme1_ap203.stp | NA | NA | PMI_PARSE_FAILURE |
| "nist_ctc_01_asme1_ap242-e1.stp" | 9 | 2 | "SUMMARY_ONLY" |
| "nist_ctc_02_asme1_ap242-e2.stp" | 7 | 0 | "SUMMARY_ONLY" |
| "nist_ctc_03_asme1_ap242-e2.stp" | 9 | 1 | "SUMMARY_ONLY" |
| "nist_ctc_04_asme1_ap242-e1.stp" | 6 | 3 | "SUMMARY_ONLY" |
| "nist_ctc_05_asme1_ap242-e1.stp" | 1 | 5 | "SUMMARY_ONLY" |
| "nist_ftc_06_asme1_ap242-e2.stp" | 14 | 10 | "SUMMARY_ONLY" |
| "nist_ftc_07_asme1_ap242-e2.stp" | 12 | 5 | "SUMMARY_ONLY" |
| nist_ftc_08_asme1_ap242-e1-tg.stp | NA | NA | PMI_PARSE_FAILURE |
| "nist_ftc_08_asme1_ap242-e2.stp" | 9 | 1 | "SUMMARY_ONLY" |
| "nist_ftc_09_asme1_ap242-e1.stp" | 14 | 8 | "SUMMARY_ONLY" |
| "nist_ftc_10_asme1_ap242-e2.stp" | 19 | 7 | "SUMMARY_ONLY" |
| "nist_ftc_11_asme1_ap242-e2.stp" | 5 | 1 | "SUMMARY_ONLY" |
| "nist_stc_06_asme1_ap242-e3.stp" | 14 | 3 | "SUMMARY_ONLY" |
| "nist_stc_07_asme1_ap242-e3.stp" | 39 | 0 | "SUMMARY_ONLY" |
| "nist_stc_08_asme1_ap242-e3.stp" | 7 | 0 | "SUMMARY_ONLY" |
| "nist_stc_09_asme1_ap242-e3.stp" | 22 | 0 | "SUMMARY_ONLY" |
| "nist_stc_10_asme1_ap242-e2.stp" | 25 | 2 | "SUMMARY_ONLY" |

## Totals, failures, and recommendation

- Generated: 24; TP=60, FP=0, FN=0; mean absolute OCCT-versus-analytic volume error=0.001170%; mean quiddity time=0.562 s.
- NIST: 33 files; 1 quiddity failures; 33 files with unscored hole truth.
- A deliberate negative control changed `generated_01.step`'s first truth diameter by +1 mm: the runner reported TP=1, FP=1, FN=1 for that file.
- Licence: quiddity 0.7.1-rc.1 declares Apache-2.0; the corresponding `LICENSE` and `NOTICE` are included beside this report.

**Recommendation:** retain quiddity as a narrow, independent candidate oracle for through-hole count, diameter and axis position on simple prismatic STEP parts. The generated suite scored 60/60 holes with no false positives or negatives and the OCCT volume check agreed with analytic truth within the measured error above. Do not treat it as a general feature oracle yet: this spike did not measure blind holes, fillets, chamfers, bosses or patterns, and the NIST files could not be scored for holes because the current PMI reader exposes counts without individual callouts. No workspace dependency was added.

## Not measured

Blind-hole recognition; fillet/chamfer/boss/pattern precision and recall; NIST hole precision and recall; body-volume agreement from quiddity itself; robustness across units, placements, assemblies and freeform surfaces. Generated STEP files are all below 200 kB. Results are geometric recognition measurements, not manufacturing or tolerance validation.
