# Seeded fit repair benchmark

`cases.tsv` is the corpus. Each row names a disposable project copy, a parameter to seed, and the expected repair class. The three compact fixture projects cover a peg and hole, a lid locating slot, and a shaft and bore with a printed tolerance parameter. Each has tight and loose positive seeds plus protected, no-range, and rejected negative cases. The earlier copied reference project rows were removed because they did not measure the reference projects' real fits; the actual reference geometry needs dedicated parametric fit declarations before it can be added honestly.

Run from the repository root with OpenSCAD available:

```sh
SCAD_CHECK_BIN="$CARGO_TARGET_DIR/release/scad-check" sh bench/repair/run.sh
```

The runner measures one unseeded baseline per project, asks `repair --result-json` for a proposal, then applies the proposed value to a separate copy and runs `validate --all --result-json`. `REPAIR_BENCH_BASELINE_ONLY=1` prints a baseline summary and exits 3 if any baseline check fails. `REPAIR_BENCH_SELFTEST=1` substitutes each proposed value with its seeded bad value; the selftest exits 3 only when every proposal is caught by the independent validation. `jq` is used only to inspect the CLI's JSON envelope; the runner uses POSIX shell and no Python.
