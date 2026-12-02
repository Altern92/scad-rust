# scad-rust

A Rust migration of the OpenSCAD assembly validation skill. The skill is in
`scad-modeler/SKILL.md` and registers as `scad-rust`.

## Validation workflow

`scad-check` runs the validation pipeline in Rust and invokes the OpenSCAD CLI
for geometry rendering. The pipeline emits individual `CHECK_RESULT` lines,
a coverage summary, and a signed `build/.validation_state.json` receipt.
Register `scad-check hook stop-gate` as the Claude Code Stop hook to enforce
receipt freshness and provenance. Keep the companion OpenSCAD CAD skill for
the shared modeling workflow.

## Build and validate

Build the release binary with the Rust toolchain defined in the workspace.
Use an OpenSCAD CLI with the Manifold backend. Set `OPENSCAD` to its executable
path if OpenSCAD is outside `PATH`. The validation commands require no Python
interpreter.

```sh
cd scad-modeler
bash scripts/setup_rust.sh
./bin/scad-check list --exit-map
# Run from a CAD project directory, with the installed binary on PATH.
scad-check validate --all
scad-check check-rules --project-dir .
scad-check validate parts/example.scad
```

## Compare against the reference implementation

For developer tests, set `SCAD_PYTHON` to an environment with the pinned packages listed in
`contract/upstream/d9bb7cc/oracle_env.txt`. For differential comparisons set
`SCAD_ORACLE_REPO` to a local mirror of
[Altern92/openscad-cad-skills](https://github.com/Altern92/openscad-cad-skills).
The original implementations are identified by the historical `e42df09` and
release `d9bb7cc` contracts.

```sh
bash tests/diff/run_diff.sh --phase F3
bash tests/diff/run_diff.sh --phase F4
bash tests/diff/test_receipt_sign.sh
```
