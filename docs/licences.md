# Licence inventory

**Not legal advice.** This is a technical inventory of what code goes into `scad-check` and
the release archives, and under which licence each part is published. It says nothing about
what those licences require of you. Snapshot: 2026-12-05, `Cargo.lock` on branch `agent/h6`.

Marks: ✓ = read from the crate metadata or the upstream licence file named next to it;
◇ = not checked.

The CI gate is `cargo deny check licenses advisories sources` (job `deny` in
`.github/workflows/ci-deps.yml`: on PRs that change dependencies, weekly and before a release; policy in `scad-modeler/rust/deny.toml`). Run it locally from the
repository root:

```sh
cargo deny --all-features --manifest-path scad-modeler/rust/Cargo.toml check licenses advisories sources
```

## (a) Rust crates

All crates come from crates.io; the lock file has no git or path dependencies besides the
five workspace crates (`grep -c 'source = "git' Cargo.lock` → 0). The workspace crates are MIT
(`[workspace.package] license`). ✓

| Feature set | Crates (incl. 5 workspace) | Command |
|---|---|---|
| default (what the release ships) | 291 | `cargo deny list -l crate \| grep -c @` |
| `--all-features` (= `--features occt`) | 306 | `cargo deny --all-features list -l crate \| grep -c @` |

Crates per licence term. A crate licensed `MIT OR Apache-2.0` counts under both, so the
columns do not add up to the crate total. Command: `cargo deny [--all-features] list -l license`. ✓

| Licence | default | `--all-features` |
|---|---:|---:|
| MIT | 266 | 277 |
| Apache-2.0 | 205 | 215 |
| Zlib | 10 | 11 |
| Unlicense | 7 | 8 |
| Apache-2.0 WITH LLVM-exception | 3 | 3 |
| BSD-2-Clause | 3 | 3 |
| BSD-3-Clause | 3 | 3 |
| LGPL-2.1-or-later | 2 | 2 |
| Unicode-3.0 | 2 | 2 |
| 0BSD | 1 | 1 |
| BSL-1.0 | 1 | 1 |
| MIT-0 | 1 | 1 |
| LGPL-2.1 | 0 | 3 |

Notes:

- `LGPL-2.1-or-later` appears only as one alternative in `r-efi` (`MIT OR Apache-2.0 OR
  LGPL-2.1-or-later`); cargo-deny satisfies it via MIT. It is not in the allow list. ✓
- `Unicode-3.0` is an `AND` term (`unicode-ident`: `(MIT OR Apache-2.0) AND Unicode-3.0`), so it
  must be allowed. ✓
- `LGPL-2.1` (deprecated SPDX id) is declared by `occt-sys 7.8.1`, `opencascade-sys 0.3.0` and
  `opencascade 0.3.0`, all under `--features occt` only. `deny.toml` allows it for these three
  crates by name, not globally. ✓ (`~/.cargo/registry/src/*/occt-sys-7.8.1/Cargo.toml`)
- `truck-meshalgo` is built without its default `vtk` feature: it pulled `vtkio 0.6.3`, whose
  pinned `lz4_flex 0.7` and `quick-xml 0.22` carry RUSTSEC-2026-0041, -0194 and -0195 and no
  semver-compatible fix. scad-check never used VTK. That also removed `xz2`/`lzma-sys`. ✓

## (b) Native (C/C++) code compiled into the binary

Found by listing crates with a build script (`cargo metadata --all-features`, targets of kind
`custom-build`) and reading the ones that run `cmake`/`cc`/`cxx_build`.

### Default features (shipped)

| Library | Comes in via | How it is built and linked | Licence |
|---|---|---|---|
| Manifold v3.5.5 (commit `32271a1`) | `manifold3d 0.4.2` → `manifold-csg 0.4.2` → `manifold-csg-sys 3.5.106` | The build script `git clone`s `https://github.com/elalish/manifold.git` at tag `v3.5.5` and builds it with CMake, `BUILD_SHARED_LIBS=OFF`; linked **static** (`rustc-link-lib=static=manifold`, `manifoldc`). Not a crates.io source, so cargo-deny's `sources` check does not see it. | Apache-2.0 ✓ (`$OUT_DIR/manifold-src/LICENSE`) |
| Clipper2 (commit `46f6391`) | Manifold CMake `FetchContent` (`MANIFOLD_USE_BUILTIN_CLIPPER2=ON`) | Static (`static=Clipper2`) | BSL-1.0 ✓ (`$OUT_DIR/build/_deps/clipper2-src/LICENSE`) |
| oneTBB v2022.3.0 | Manifold CMake `FetchContent` (`MANIFOLD_USE_BUILTIN_TBB=ON`, from the default `parallel` feature of `manifold3d`) | Static (`static=tbb`) | Apache-2.0 ✓ (`$OUT_DIR/build/_deps/tbb-src/LICENSE.txt`); the repo also carries `third-party-programs.txt` (ITT Notify, hwloc, gperftools, …) — which of those end up in the static library ◇ |
| Code inside Manifold under other terms | — | — | `src/svd.h` MIT ✓; `src/quickhull.*` "derived from the public domain work of Antti Kuukka" ✓; `include/manifold/linalg.h` "based on linalg.h … public domain" ✓; other files not reviewed ◇ |
| C++ standard library | system | Dynamic: `/usr/lib/libc++.1.dylib` on macOS (`otool -L` on a default build); `libstdc++.so` on Linux (allowed by `scripts/check-links.sh`, not measured here ◇) | OS component ◇ |

`$OUT_DIR` = `target/<profile>/build/manifold-csg-sys-<hash>/out`. Measured on macOS:
`otool -L target/debug/scad-check` lists only CoreFoundation, `libiconv`, `libc++` and
`libSystem`, so Manifold, Clipper2 and TBB are inside the binary.

### `--features occt` (not shipped)

| Library | Comes in via | How it is built and linked | Licence |
|---|---|---|---|
| OpenCASCADE Technology 7.8.1 | `opencascade 0.3.0` (default feature `builtin`) → `opencascade-sys 0.3.0` → build-dep `occt-sys 7.8.1` | Source **vendored** in the `occt-sys` crate (`OCCT/`), built with CMake `BUILD_LIBRARY_TYPE=Static`, every optional third-party (`USE_TBB`, `USE_FREETYPE`, `USE_OPENGL`, `USE_VTK`, …) set `FALSE`; `opencascade-sys` links it static (`is_dynamic` comes from `BUILD_SHARED_LIBS`, unset → static). | LGPL-2.1 with the "Open CASCADE exception" ✓ (`~/.cargo/registry/src/*/occt-sys-7.8.1/OCCT/LICENSE_LGPL_21.txt`, `OCCT_LGPL_EXCEPTION.txt`) |
| cxx bridge, `rust-occt` glue | `cxx 1.0.205`, `cxx-build`, `opencascade-sys` `build.rs` | Static (`static=rust-occt`) | `cxx`: MIT OR Apache-2.0 ✓; glue: part of `opencascade-sys`, LGPL-2.1 ✓ |
| C++ standard library | `link-cplusplus 1.0.12` | Dynamic, system | ◇ |

The release workflow builds `-p scad-check` with default features, so OCCT is not in the
release archives. A user who builds `--features occt` gets OCCT statically linked into their
binary.

## (c) External programs called at runtime (not shipped)

From `grep -rn 'Command::new' scad-modeler/rust/crates` (excluding tests). Each is looked up
on `PATH` or through an environment variable; none is bundled.

| Program | Where | How it is found | Licence |
|---|---|---|---|
| OpenSCAD | `process::openscad()`, used by render, validate, behaviour, motion sweep, fasteners, `doctor` | `$OPENSCAD`, else `openscad` on `PATH` | GPL-2.0 with a CGAL linking exception ✓ (`https://github.com/openscad/openscad/blob/master/COPYING`) |
| Gmsh | `fea/mesh.rs`, `doctor` | `$GMSH`, else `gmsh` | GPL-2.0-or-later with a linking exception ✓ (`https://gitlab.onelab.info/gmsh/gmsh/-/raw/master/LICENSE.txt`) |
| CalculiX (`ccx`) | `fea/calculix.rs` | `$CCX`, else `ccx` | GPL-2.0 ✓ ([upstream licence](https://github.com/GeneralElectric/CalculiX/blob/master/LICENSE)) |
| Bambu Studio (slicer oracle) | `slicer_oracle.rs` | `$SLICER_BIN`, else the macOS app bundle | AGPL-3.0 ✓ (GitHub licence API, `bambulab/BambuStudio` `LICENSE`) |
| `/bin/bash` | `check_rules.rs`, project-defined shell gates | fixed path | OS component ◇ |
| `date` | `scad-check` `main.rs` | `PATH` | OS component ◇ |
| BOSL2 (OpenSCAD library, not a program) | fixtures and examples use it through OpenSCAD | `OPENSCADPATH` | BSD-2-Clause ✓ (`https://github.com/BelfrySCAD/BOSL2/blob/master/LICENSE`) |

The internal FEA solve runs in Rust (`faer`); optional comparisons and benchmarks can invoke CalculiX.

## (d) What the release archives contain

Read from `.github/workflows/release.yml` and `scripts/package-release.sh`. Two archives per
tag, `scad-check-<version>-linux-x64.tar.gz` and `scad-check-<version>-macos-arm64.tar.gz`, each
with a `.sha256`. Inside `scad-check-<version>-<platform>/`:

- `scad-modeler/bin/scad-check` — the binary, `cargo build --release --locked -p scad-check`,
  **default features** (Rust crates from (a) default column + Manifold, Clipper2, oneTBB from (b));
  `scripts/check-links.sh` fails the release if it links anything outside the OS.
- `scad-modeler/*` except `rust/`, `tests/`, `tests-py/`, `bin/` (skill text, `contract/`,
  `examples/`, `gen/`, `kit/`, `references/`, `scripts/`, `templates/`, `rules_manifest.yaml`).
- `openscad-cad/`, `openscad-organic/`, `references/`.
- `INCIDENTS.json`, `install.sh`, `LICENSE` (MIT, this project), `README.md`, `CHANGELOG.md`.

The archives contain no third-party licence texts or notices for the crates in (a) or the
native libraries in (b); only the project's own `LICENSE`. No OpenSCAD, Gmsh, Bambu Studio,
BOSL2 or OCCT files are shipped.

## Open items (◇)

- Which `third-party-programs.txt` components of oneTBB are compiled into the static `libtbb`.
- Licence headers of Manifold source files beyond `svd.h`, `quickhull.*`, `linalg.h`.
- Linux release binary: dynamic libraries not measured here (`ldd`); only the allow list in
  `scripts/check-links.sh` was read.
- System libraries (`libc++`/`libstdc++`, `bash`, `date`): OS components, not checked.
