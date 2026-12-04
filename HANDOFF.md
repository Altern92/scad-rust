# Maintainer handoff

- PR #1 carries the Rust validation candidate and all 39 reference checker mappings.
- The last validation run passed the Linux and Windows CI checks at `d378906`.
- Linux and Windows x64 release binaries were built from `c09703a`. Benchmark results are in `bench/2026-12-03/` and identify their measured revisions.
- Build prerequisites are Rust 1.98+, Cargo, Git, CMake, and a native C/C++ toolchain. On macOS, install the Xcode Command Line Tools and CMake.
- Install an OpenSCAD CLI with the Manifold backend for geometry tests. Set `OPENSCAD` to its absolute executable path and `OPENSCADPATH` to the parent of the BOSL2 library when needed.
- Build from the repository root with `cargo build --release --locked --manifest-path scad-modeler/rust/Cargo.toml -p scad-check`.
- Run the Rust tests with `cargo test --workspace --locked --manifest-path scad-modeler/rust/Cargo.toml`.
- The maintainer takes over testing on the Mac mini. The macOS build and runtime await that check.
- Python reference self-replay recorded 113 Linux and 660 Windows mismatches. Corpus replay is paused pending the maintainer's confirmation that the reference is frozen.
- Full Linux/Windows parity and full mutation coverage remain open. Python remains the default until both promotion criteria pass.
