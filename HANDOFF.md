# Maintainer handoff

- Platforms: macOS (arm64) and Linux (x64). No Windows code or CI job.
- The repository has no Python. The frozen Python skill `openscad-cad-skills` `01c0132` is only the behavioural
  reference; open work is in [`NEXT.md`](NEXT.md).
- Build prerequisites: Rust 1.98+, Git, CMake, a C/C++ toolchain. Optional: Gmsh CLI (`check-fea`, modal
  `check-dynamics`); `--features occt` (OpenCASCADE, needs `CMAKE_POLICY_VERSION_MINIMUM=3.5` with CMake 4) for
  foreign STEP surfaces.
- Runtime: an OpenSCAD CLI with the Manifold backend (`OPENSCAD` if not on `PATH`; `OPENSCADPATH` for BOSL2).
- Checks before a merge to `main`:

  ```sh
  cargo fmt --all --check --manifest-path scad-modeler/rust/Cargo.toml
  cargo clippy --workspace --all-targets --release --locked --manifest-path scad-modeler/rust/Cargo.toml -- -D warnings
  cargo test --workspace --release --locked --manifest-path scad-modeler/rust/Cargo.toml
  SCAD_TEST_REQUIRE_TOOLS=1 SCAD_CHECK_BIN="$CARGO_TARGET_DIR/release/scad-check" bash scad-modeler/tests/run_all.sh
  ```

- CI is tiered (`docs/ci-policy.md`): `ci-fast.yml` per PR (fmt, check, debug tests, Linux); `ci-nightly.yml`;
  `ci-full.yml` Mon/Wed/Fri and before every release (lint, all/no-default features, Rust tests and the fixture suite on
  Linux and macOS, OCCT on both); `ci-deps.yml` (cargo-deny, MSRV 1.98) on dependency changes and weekly; `ci-weekly.yml`.
