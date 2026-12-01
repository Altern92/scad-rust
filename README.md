# scad-rust

A Rust migration of the OpenSCAD assembly validation skill. The skill is in
`scad-modeler/SKILL.md` and registers as `scad-rust`.

## Development status

This is a development snapshot. The mixed dispatcher uses Rust for the admitted
checks and Python for the remaining checks. Fasteners, motion sweep, behavior,
and release printability still use the pinned Python implementation in mixed
mode. Keep the companion OpenSCAD CAD skill installed for the shared modeling
workflow.

The repository includes native mesh and geometry checks, assembly sequencing,
strength calculations, and HMAC receipts. The Stop hook migration and final
shadow acceptance remain open.

## Build and validate

Build the release binary with the Rust toolchain defined in the workspace.
Use an OpenSCAD CLI with the Manifold backend and configure the Python
environment for the remaining checks.

```sh
cd scad-modeler
bash scripts/setup_rust.sh
./bin/scad-check list --exit-map
# Run from a CAD project directory.
bash /path/to/scad-rust/scad-modeler/scripts/validate_scad.sh --all
```

Set `SCAD_PYTHON` to an existing environment with the pinned packages listed in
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
