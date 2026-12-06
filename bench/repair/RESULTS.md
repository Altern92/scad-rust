# Repair benchmark results

Attempted: 2026-12-06  Commit: `777d97f`  OpenSCAD: `Incompatible processor. This Qt build requires the following features:`

OpenSCAD did not produce renderable fit records for 15/15 cases. The displayed 0/6 is not a measured repair rate; the gate remains unverified.

| Case | Class | Result | Tries | Seed | Detail |
|---|---|---:|---:|---:|---|
| peg_fix | fixable | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| peg_protected | not_repairable_protected | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| peg_no_range | not_repairable_no_range | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| peg_breaks_check | fix_breaks_other_check | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| lid_fix | fixable | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| lid_protected | not_repairable_protected | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| lid_no_range | not_repairable_no_range | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| lid_breaks_check | fix_breaks_other_check | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| shaft_fix | fixable | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| shaft_protected | not_repairable_protected | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| shaft_no_range | not_repairable_no_range | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| shaft_breaks_check | fix_breaks_other_check | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| reference_plate_fit | fixable | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| reference_enclosure_fit | fixable | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |
| reference_gear_fit | fixable | NO_RESULT | 0 | 0.20 | repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate |

`REPAIR_BENCH fixable=6 fixed=0 rate=0% max_tries=0 regressions=0 negatives_ok=0/9`
