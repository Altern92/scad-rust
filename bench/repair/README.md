# Seeded fit repair benchmark

`cases.tsv` is the corpus. Each row names a disposable project copy, a parameter to seed, and the expected repair class. The three compact fixture projects cover a peg and hole, a lid locating slot, and a shaft and bore with a printed tolerance parameter. Three copied reference projects add a separate parametric round-fit fixture while retaining the source project files.

Run from the repository root with OpenSCAD available:

```sh
SCAD_CHECK_BIN="$CARGO_TARGET_DIR/release/scad-check" sh bench/repair/run.sh
```

The runner measures one unseeded baseline per project, asks `repair --result-json` for a proposal, then applies the proposed value to a separate copy and runs `validate --all --result-json`. `REPAIR_BENCH_SELFTEST=1` substitutes each proposed value with its seeded bad value; the gate must fail with exit 3. `jq` is used only to inspect the CLI's JSON envelope; the runner uses POSIX shell and no Python.
