# Repair benchmark results

Measured: 2026-12-06  Commit: `89d510f`  OpenSCAD: `OpenSCAD version 2026.10.11`

| Case | Class | Result | Tries | Seed | Detail |
|---|---|---:|---:|---:|---|
| peg_tight | fixable | REGRESSION | 1 | 0.10 | accepted |
| peg_loose | fixable | REGRESSION | 1 | 0.45 | accepted |
| small_tight | fixable | REGRESSION | 2 | 0.02 | accepted |
| small_loose | fixable | REGRESSION | 2 | 0.30 | accepted |
| pin_tight | fixable | REGRESSION | 1 | 0.05 | accepted |
| pin_loose | fixable | REGRESSION | 1 | 0.40 | accepted |
| peg_protected | not_repairable_protected | NEGATIVE_OK | 0 | 0.10 | not repairable: parameter is protected |
| peg_no_range | not_repairable_no_range | NEGATIVE_OK | 0 | 0.45 | not repairable: no allowed range; declare "gain" or run with measured gain |
| peg_breaks_check | fix_breaks_other_check | NEGATIVE_OK | 2 | 0.10 | rejected: target fit still fails; rejected: target fit still fails |
| small_protected | not_repairable_protected | NEGATIVE_OK | 0 | 0.30 | not repairable: parameter is protected |
| small_no_range | not_repairable_no_range | NEGATIVE_OK | 0 | 0.02 | not repairable: no allowed range; declare "gain" or run with measured gain |
| small_breaks_check | fix_breaks_other_check | NEGATIVE_OK | 2 | 0.30 | rejected: target fit still fails; rejected: target fit still fails |
| pin_protected | not_repairable_protected | NEGATIVE_OK | 0 | 0.05 | not repairable: parameter is protected |
| pin_no_range | not_repairable_no_range | NEGATIVE_OK | 0 | 0.40 | not repairable: no allowed range; declare "gain" or run with measured gain |
| pin_breaks_check | fix_breaks_other_check | NEGATIVE_OK | 2 | 0.05 | rejected: target fit still fails; rejected: behavior got worse |

`REPAIR_BENCH fixable=6 fixed=0 rate=0% max_tries=2 regressions=12 negatives_ok=9/9`
