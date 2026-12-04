# Rust CLI status

Current user and agent commands use `scad-check <subcommand>`; the supported
names are listed by `scad-check --help`. Use `validate_scad.sh` and `install.sh`
only as the documented shell entry-point shims. This page summarizes archived
parity measurements. It is not a procedure for running the retired comparator.

## Current status (2026-12-04)

Linux and macOS only. Acceptance evidence is the Rust workspace tests and the shell fixture suite run
with `SCAD_CHECK_BIN` and no Python on the machine; see `NEXT.md` for open work. Everything below is history.

## Historical measurement summary

The former 7,039-invocation Linux corpus recorded zero capture errors. Its
archived replay reported 6,926 matches and 113 mismatches. The mismatch counts
were 70 FEA, 24 STEP, 10 behavior, four fasteners, four validation, and one
rules result. These are historical observations, not current acceptance gates.

A 246-record Rust diagnostic replay returned 179 matches, 65 mismatches, and
two execution errors. The source comparison found 4,989 byte-identical records
and 2,050 records with changed checker content. Of the 67 diagnostic
differences and errors, 52 used changed content and 15 used identical content.
Those distinctions governed which records could be used as evidence.

The first-record diagnostic across 36 checkers returned 33 matches and three
differences. The differences involved sensitivity exit behavior, missing FEA
solver behavior, and a nested gate marker in the rules report. The native CLI's
exit contract is 0 PASS, 2 not checked, 3 FAIL, 4 usage, 5 inconclusive, and 1
crash only. Preserve that contract; do not infer an exit code from old records.

Historical pilot samples were narrow and do not establish full parity. In the
local Linux pilots the Rust command matched 179 and mismatched 65 records; in
the Windows package sample it matched 14 of 18 selected records. The project
direction is Linux and macOS, so current acceptance evidence is the Rust
workspace tests and the shell fixture suite run with `SCAD_CHECK_BIN`.

## Current checks

```sh
cargo fmt --all --check --manifest-path scad-modeler/rust/Cargo.toml
cargo clippy --workspace --all-targets --release --locked --manifest-path scad-modeler/rust/Cargo.toml -- -D warnings
cargo test --workspace --release --locked --manifest-path scad-modeler/rust/Cargo.toml
SCAD_CHECK_BIN="$CARGO_TARGET_DIR/release/scad-check" bash scad-modeler/tests/run_all.sh
```

For project validation, run `scad-check validate --all` and
`scad-check check-rules --project-dir .`. Run other checks by their exact
subcommand names from `scad-check --help`, such as `scad-check check-collisions`
or `scad-check check-printability`.
