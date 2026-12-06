# Repair benchmark results

Attempted: 2026-12-06. Commit: `777d97f`. OpenSCAD: `Incompatible processor. This Qt build requires the following features:`.

The recorded round-two run belongs to the superseded corpus and is not a measurement of the corrected cases. The three copied reference-project rows were removed; repair must be measured again on the current 15-case corpus with OpenSCAD. The sandbox cannot run OpenSCAD, so no current repair rate is claimed.

| Current corpus | Cases | Fixable | Non-fixable |
|---|---:|---:|---:|
| Peg and hole, lid locating slot, shaft and bore | 15 | 6 | 9 |

Run `REPAIR_BENCH_BASELINE_ONLY=1 sh bench/repair/run.sh` first. The full current result table will be written here by the benchmark runner on the OpenSCAD host.
