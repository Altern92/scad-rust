# Archived release contract

This directory records immutable provenance and baseline coverage for the
`d9bb7cc` Rust release. Its manifests and receipts are historical evidence;
they are not an executable workflow and must not be used to generate new
baseline data.

For current development, build and test the Rust workspace with Cargo, then run
the shell fixture suite with `SCAD_CHECK_BIN` set to the release executable:

```sh
cargo build --release --offline --locked -p scad-check --manifest-path scad-modeler/rust/Cargo.toml
cargo test --release --offline --locked --manifest-path scad-modeler/rust/Cargo.toml
SCAD_CHECK_BIN="$CARGO_TARGET_DIR/release/scad-check" bash scad-modeler/tests/run_all.sh
```

`fixtures.tsv`, `stub_cases.tsv`, and `semantic_cases.tsv` preserve the former
scenario inventory. Do not regenerate them from this archived snapshot.
