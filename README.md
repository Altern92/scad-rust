# scad-rust

A Rust migration of the OpenSCAD assembly validation skill. The assembly skill
is in `scad-modeler/SKILL.md` and registers as `scad-modeler`.

## Install the skill suite

The suite includes `openscad-cad`, `scad-modeler`, and `openscad-organic`.
Extract the native release for your platform and use the included executable
when installing the skills from this checkout.

```sh
bash install.sh --bin /path/to/bin/scad-check --target "$HOME/.claude/skills"
```

In Git Bash on Windows, pass the path to `scad-check.exe`. The installer
preserves existing skill directories by default. It copies shared references
alongside the skills. Add the installed `scad-modeler/bin` directory to PATH
for direct commands from arbitrary projects.

## Validation workflow

`scad-check` runs the validation pipeline in Rust and invokes the OpenSCAD CLI
for geometry rendering. The pipeline emits individual `CHECK_RESULT` lines,
a coverage summary, and a signed `build/.validation_state.json` receipt.
Register `scad-check hook stop-gate` as the Claude Code Stop hook to enforce
receipt freshness and provenance. Keep the companion OpenSCAD CAD skill for
the shared modeling workflow.

## Build and validate

Install Rust 1.98 or newer with Cargo and a native C/C++ toolchain.
`manifold-csg-sys` uses Git and CMake to build Manifold from source. Keep
`git`, `cmake`, and the compiler on `PATH`. The initial build needs network
access to fetch Rust dependencies and the Manifold source.

On Ubuntu or Debian, install the compiler and Make with `build-essential`.

```sh
sudo apt-get update
sudo apt-get install build-essential cmake git
```

On macOS, install the Xcode Command Line Tools and use Homebrew for CMake.

```sh
xcode-select --install
brew install cmake
```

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

## Install a Windows x64 release

Save the Windows archive and its `.sha256` file in the same folder. Run the
installer from PowerShell. It verifies the archive and returns the path to the
installed executable under `%LOCALAPPDATA%\scad-check`.

```powershell
$scadCheck = & .\scad-modeler\rust\install-windows.ps1 -Archive .\scad-check-0.2.0-windows-x64.tar.gz
& $scadCheck --version
& $scadCheck validate --project-dir C:\path\to\cad-project --all
```

Windows validation uses a temporary ASCII alias for a Unicode project folder.
With OpenSCAD 2026.06.04, use ASCII path components in the `use` and `include`
directives inside that project.

## Install a Linux x64 release

The 0.2.0 x64 archive requires glibc 2.38 or newer and the system C++ runtime.
Keep the archive directory layout when extracting the release and run
`bin/scad-check` from that layout. For static FEA and modal analysis, make
the Gmsh CLI available on `PATH` or set `GMSH` to its executable path.

```sh
sha256sum -c scad-check-0.2.0-linux-x64.tar.gz.sha256
tar -xzf scad-check-0.2.0-linux-x64.tar.gz
./scad-check-0.2.0-linux-x64/bin/scad-check --version
```

## Generate a portable GenKit project

Use the requirements schema under `scad-modeler/gen/schema.json`. The
generator places the required SCAD kit sources beside the generated model so
the output directory can be moved as a unit.

```sh
scad-check emit-part requirements.json --check
scad-check emit-part requirements.json --output project/part.scad
```

For `kind: "box_with_lid"`, use `--output project/assembly.scad` to generate
the assembly, its two parts, and the corresponding joint and behavior
declarations.

## Drawing dimensions

The drawing checker uses millimetres for mesh measurements and stack-up
links. Set `"units": "in"` at the top level of `drawing.json` to display
decimal inches in SVG and DXF. Drawing geometry remains in millimetres.
With `"hole_dims": "ordinate"` on a part, grouped coordinates share a
label and draw extension lines from their hole centres.
Run `scad-check check-drawing` from the project directory. When running it
from elsewhere, pass the drawing and build paths explicitly with `--drawing`
and `--build-dir`.

## STEP geometry

Import closed STEP solids defined in millimetres with planar or cylindrical
faces for mesh-based checks. For multi-solid imports, the solids' axis-aligned
bounds must be separated. Exporting an STL preserves its triangular facets as
STEP faces. To verify an export, compare it with the original STL.

```sh
scad-check import-step --step part.step --output part.stl
scad-check export-step --stl part.stl --output exported.step
scad-check check-step --step exported.step --stl part.stl
```

To validate a native STEP part in a mixed assembly, place the STEP and a SCAD
wrapper next to each other in `parts/`. The wrapper names the corresponding
STEP source and keeps the normal validation declarations. For example,
`parts/plate.scad` can contain the following.

```openscad
// STEP_SOURCE: plate.step
// EXPECTED_BBOX: [60, 40, 5]
// EXPECTED_THROUGH_HOLES: 4
module plate() {
    import(str(SCAD_STEP_DIR, "/plate.stl"));
}
plate();
```

`validate --all` prepares the declared STEP with the Rust importer before
rendering and checks the wrapper's STL against the STEP. Use the wrapper's
module in `assembly.scad` and apply its placement there. The signed receipt
includes the STEP source hash.

Set `SCAD_GEOMETRY_STATS=1` to print the validation process's STL load count,
source and decoded bytes, and number of spatial indexes built.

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
