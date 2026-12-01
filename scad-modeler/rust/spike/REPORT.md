# F0-04 Rust geometry crate spike

Fixture: `tests/fixtures/p27_strength/s2/blk_655.stl` and `blk_670.stl` (used in place; no fixture edits). Oracle: interpreter and pinned environment from `contract/oracle_env.txt`, including trimesh 5.2.0 and python-fcl 0.7.0.11.

Crates were pinned exactly in `Cargo.toml` and `Cargo.lock`: `stl_io 0.11.0`, `parry3d-f64 0.31.1`, and `manifold3d 0.4.2` (C++ dependency `manifold-csg-sys 3.5.106`). The spike reads both fixture STL files, creates Parry triangle meshes, queries distance/contact, imports both meshes to Manifold, performs intersection, and reports volumes.

## Oracle and Rust measurements

| Measurement | trimesh 5.2.0 / python-fcl | Rust spike |
|---|---:|---:|
| A vertices / triangles | 201 / 398 | 201 / 398 |
| B vertices / triangles | 201 / 398 | 201 / 398 |
| A volume | 7909.318297763163 | 7909.318297763163 |
| B volume | 7907.241622901011 | 7907.241622901010 |
| Pair collision / contact | collision: true | contact: true |
| Internal minimum distance | 0.0 | 0.0 |
| Intersection volume | 7907.241622901010 | 7907.241622901010 |

Both meshes are watertight in trimesh. The Rust spike does not yet implement STL vertex welding; this fixture's STL importer result has matching vertex and triangle counts in both languages.

For a second probe, translate `blk_655.stl` by 100 mm along X with trimesh and export it into a temporary STL. The FCL oracle and Parry both measured a positive separation of `80.000000000000` mm. Parry reported no contact and Manifold reported zero intersection volume.

## Verdicts

stl_io: OK
parry3d-f64: OK
manifold3d: OK

## Reproduction

From `rust/spike`:

```sh
cargo build --release --locked
./target/release/scad-geometry-spike ../../tests/fixtures/p27_strength/s2/blk_655.stl ../../tests/fixtures/p27_strength/s2/blk_670.stl
```

The build requires CMake and a C++ toolchain. For this run CMake 4.4.5 was supplied from a temporary tools directory.

Python oracle measurements were obtained with the exact interpreter named in `contract/oracle_env.txt`, loading both files with `trimesh.load(..., force="mesh")`, checking `CollisionManager.in_collision_internal()` and `.min_distance_internal()`, and calling `trimesh.boolean.intersection(..., engine="manifold")`.
