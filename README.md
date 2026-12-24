# scad-rust

[Claude Code](https://docs.anthropic.com/en/docs/claude-code) skills for parametric OpenSCAD
design, from a single part to a multi-part mechanical assembly, with a native Rust checker
(`scad-check`). The model is checked automatically before export: dimensions, holes,
collisions, screws and full motion sweeps.

This is the successor of [openscad-cad-skills](https://github.com/Altern92/openscad-cad-skills)
(Python). That repository is frozen at commit `01c0132` and serves only as the functional
reference. This repository has no Python: every checker, the GenKit generator, the stop hook
and the test harness run as `scad-check` subcommands or shell scripts.
Supported platforms: macOS and Linux.

## What it catches

![Animated: left, gears at 38.5 mm, a red overlap appears where a tooth cuts into the pinion; right, gears at 38.845 mm turn cleanly. Captions show the checker FAIL and OK lines.](scad-modeler/examples/gear_reduction/jam_vs_gear_dist.gif)

An 11-tooth pinion and a 66-tooth gear, module 1. The textbook centre distance is
m·(z1+z2)/2 = **38.5 mm**, and that is what the original example used, with a
renders-fine, looks-fine model. But BOSL2 automatically profile-shifts small pinions, so the real
distance is **38.845 mm**. At 38.5 mm the printed gears jam (left, red). The check finds it before
anything is printed:

```text
$ scad-check validate --all
FAIL: gear axis / centre distance check (before any sweep runs):
  - centre distance pinion<->spur: axes are 38.500 mm apart (measured axes), BOSL2
    gear_dist(module 1.0, 11T/66T, profile shift auto, helical 0.0) = 38.845 mm (-0.345 mm).
CHECK_RESULT mechanics=FAIL
```

At 38.845 mm with the teeth phased to interleave, a 202-position motion sweep finds 0.139 mm of
backlash and no contact (right). This was a real bug in the example (logged as
`INC-2026-11-27-01`); the example now runs in the regression suite so it cannot rot again.
Full example: [`scad-modeler/examples/gear_reduction/`](scad-modeler/examples/gear_reduction/).
The GIF was made with the Python reference and is kept as an image.

A *skill* is a folder of instructions that Claude Code loads when a request matches it. You
ask in plain language ("design a wall bracket for a 40 mm pipe", "a 6:1 gearbox for this
motor"). The skill makes Claude plan, calculate, write the `.scad`, render it, and run the
checks below before it reports the part as done.

## Status

Port of a beta skill set that has been used on real projects since 2026-08 (enclosures,
gearboxes, racks, figurines, a large CNC machine frame). Every check exists because a real model
passed review and was still wrong; each such case is logged in [`INCIDENTS.json`](INCIDENTS.json)
(~145 entries). Open work toward 1.0.0 is tracked in [`NEXT.md`](NEXT.md).

| Measure | Value |
|---|---|
| Rust tests (`cargo test`) | unit and CLI tests for every subcommand; CI on Linux and macOS |
| Regression fixtures (`scad-modeler/tests/run_all.sh`) | ~120 fixtures, one real incident each, plus the GenKit suite |
| Planted-defect benchmark (Python reference, 2026-11-01) | 35/35 defects caught by the named check, 0/9 false alarms on clean controls |
| Agent evaluation (Python reference, 2026-11-01) | 15/15 tasks passed (n = 3 × 5) |
| Checkers | ~50 `scad-check` subcommands, wired into one command (`scad-check validate`) and a 26-rule gate |

The two benchmark rows were measured on the Python reference; the Rust port is checked against
the same fixtures. Known gaps are listed under [Limits](#limits).

## Install

Requirements: macOS or Linux, [Claude Code](https://docs.anthropic.com/en/docs/claude-code),
`git`, and OpenSCAD **2025 or newer with the Manifold backend** (macOS: `brew install --cask
openscad@snapshot`; the plain `openscad` cask is too old for `--backend=Manifold`; headless
Linux also needs `xvfb`). Set `OPENSCAD` to the executable if it is not on `PATH`.

To build from source you also need Rust 1.98 or newer, a C/C++ toolchain, CMake and Git
(`manifold-csg-sys` builds Manifold from source):

```sh
# Ubuntu / Debian
sudo apt-get install build-essential cmake git
# macOS
xcode-select --install && brew install cmake
```

1. Install the skills, as a Claude Code plugin. Inside Claude Code:

   ```
   /plugin marketplace add Altern92/scad-rust
   /plugin install scad-rust@scad-rust
   ```

   Restart Claude Code. The skills are `openscad-cad`, `scad-modeler` and `openscad-organic`.

   Or with the installer, from a clone, using a release binary or one you built:

   ```sh
   bash install.sh --bin /path/to/bin/scad-check --target "$HOME/.claude/skills"
   ```

   The installer keeps existing skill folders unless you pass `--replace`, and copies the
   shared references next to the skills. Use one route, not both: two copies of the same skill
   can drift apart. Add the installed `scad-modeler/bin` folder to `PATH` to call `scad-check`
   from any project.

2. Build the checker (skip this with a release binary). `SKILLS` is where the skill folders landed:

   ```sh
   cargo fetch --manifest-path "$SKILLS/scad-modeler/rust/Cargo.toml"   # needs network once
   bash "$SKILLS/scad-modeler/scripts/setup_env.sh"   # builds scad-modeler/bin/scad-check, runs doctor
   ```

   Optional, for `check-fea` and modal frequencies in `check-dynamics`: the
   [Gmsh](https://gmsh.info) CLI on `PATH` or in `GMSH` (GPL, runs as a separate process; the
   solver itself is in Rust).

3. Check what this machine can do:

   ```sh
   scad-check doctor     # OpenSCAD, libraries, Gmsh, printer calibration
   scad-check selftest   # runs the whole chain on a known part
   ```

4. In Claude Code, describe the part. `openscad-cad` and `scad-modeler` load on matching
   requests, or call them by name (e.g. `/scad-modeler`).

Release archives (`macos-arm64`, `linux-x64`; Linux needs glibc 2.39 or newer, built on Ubuntu
24.04) hold the three skills with the binary at `scad-modeler/bin/scad-check`. Verify, unpack and
install:

```sh
shasum -a 256 -c scad-check-<version>-<platform>.tar.gz.sha256   # sha256sum -c on Linux
gh attestation verify scad-check-<version>-<platform>.tar.gz --repo <owner>/<repo>
tar -xzf scad-check-<version>-<platform>.tar.gz
cd scad-check-<version>-<platform>
bash install.sh --bin scad-modeler/bin/scad-check --target "$HOME/.claude/skills"
```

### Windows

Download the `windows-x64` ZIP, unpack it, then run PowerShell from the extracted directory:

```powershell
powershell -ExecutionPolicy Bypass -File install.ps1 -Bin scad-modeler\bin\scad-check.exe
```

Windows support is limited: the bash helper scripts (including `validate_scad.sh`) need Git Bash
or WSL, and MCP timeouts kill only the direct child process.

Log incidents with `scad-check incidents add` (also `list`, `search`, `show`, `check`).

If you use OpenSCAD libraries (BOSL2, NopSCADlib), pin them per project with
`scad-check env-gate --write-lock`: a BOSL2 update once moved a gear's anchor and the render
still "succeeded".

## Skills

| Skill | For |
|-------|-----|
| `openscad-cad` | A single part: insert, bracket, cover, enclosure, Gridfinity bin. Writing, rendering, exporting, dimensional checks. |
| `scad-modeler` | Multi-part assemblies: gears, bearings, shafts, frames, machines. Adds calculations before geometry, centralized parameters and positions, collision, screw and motion checks, and the GenKit generator. |
| `openscad-organic` | Organic figurines: characters, creatures, miniatures. hull/skin/sweep techniques, FDM detail minimums, proportion and silhouette checks. |

`scad-modeler` builds on `openscad-cad` (render/export commands and tolerance data live there),
so install them together; the plugin and `install.sh` both do.

## GenKit: parts from parameters

For common shapes the agent does not hand-write OpenSCAD. It fills in a small JSON spec, and
`scad-check emit-part` emits a `.scad` from tested kit modules, together with the declarations
(`EXPECTED_BBOX`, hole counts) that the checks need, derived from the same numbers. The required
kit sources are placed beside the output, so the folder can be moved as a unit:

```sh
scad-check validate-schema requirements.json
scad-check emit-part requirements.json --check
scad-check emit-part requirements.json --output project/part.scad
scad-check validate project/part.scad
```

Kinds: `plate`, `plate_with_holes`, `bracket_l`, `box`, `lid`, `boss`, `hole_pattern`,
`snap_hook`, and the composite `box_with_lid` (use `--output project/assembly.scad` to get the
box, lid, `assembly.scad`, `joints.json` and `behavior.json`). Anything else is `custom`:
hand-written, with declarations required. Schema: `scad-modeler/gen/schema.json`; one example
per kind in `scad-modeler/tests/genkit/fixtures/`. On 10 real user briefs GenKit (Python
reference) produced a correct part in one shot 8 times and refused honestly twice (0 false "done").

## Running the checks by hand

Claude runs these for you. To run them yourself, from a project root with `parts/*.scad`:

```sh
scad-check validate --all             # whole project
scad-check validate parts/part.scad   # one file
scad-check check-rules --project-dir .
scad-check list --exit-map            # every subcommand and its exit codes
```

Exit codes: 0 PASS, 3 FAIL, 2 not checked, 5 inconclusive, 4 usage error, 1 crash
(`validate` keeps 1 for FAIL and 5 for missing OpenSCAD, as the old wrapper did).
`scad-modeler/scripts/validate_scad.sh` remains as a thin wrapper around `scad-check validate`.

A re-run reuses every render whose inputs (the file, its `include`/`use` closure, `-D` values,
OpenSCAD version) did not change; `SCAD_NO_CACHE=1` forces all renders. Independent renders run
in parallel. `SCAD_GEOMETRY_STATS=1` prints STL load counts, bytes and spatial indexes built.

The bundled example:

```sh
cd scad-modeler/examples/gear_reduction
scad-check validate --all
```

Declaration files in the project root switch on the deeper checks: `joints.json` (contacts and
motion, with group drivers `"parts": [...]` and a `"static"` list), `fasteners.json` (every
screw, plus `mounts`), `bores.json`, `attachments.json`, `acceptance.json`, `loads.json`,
`drawing.json`. Templates: `scad-modeler/templates/`. Parts built outside OpenSCAD count too:
export them to `build/positioned/<name>.stl`.

## Why this exists

An LLM can write OpenSCAD code that renders cleanly and still be wrong in ways a render never
shows: a bore sealed behind unbored material, two sub-features overlapping inside one part's
`union()` (invisible, since `union()` of two overlapping solids is still one valid watertight
shell), a gear pair that is fine at rest but collides 40° into its rotation. Every one of those
is a real, logged incident in [`INCIDENTS.json`](INCIDENTS.json).

The differentiator: this setup machine-verifies a *moving* assembly. Not just "does this part
look right", but "do these gears, hinges and sliders clear each other through the full range of
motion", sampled and checked automatically, with the static-collision precondition, the
declared-contact range and the sweep itself wired into one command.

## How `scad-modeler` works

```mermaid
flowchart TD
    Brief([User's design brief]) --> Intake["Intake\nconfirmed / estimated / unknown\nstatus on every number"]
    Intake --> Split["Printed vs purchased\nclassification"]
    Split --> PlanQ{"3+ parts, or\narchitecture genuinely\nuncertain?"}
    PlanQ -- yes --> Plan["Planning gate\n2+ architectures compared,\na confirmed decision"]
    PlanQ -- no --> Calc
    Plan --> Calc["Calculation table\n(assert() invariants)"]
    Calc --> NarrQ{"Feature touches a bearing /\nshaft / fastener, or shares\na union() with another feature?"}
    NarrQ -- yes --> Narr["Physical assembly narrative\ninsertion path · neighbors ·\nretention · purchased-part fit"]
    NarrQ -- no --> Geo
    Narr --> Geo["Write the geometry"]
    Geo --> Validate["Validation chain\nconnectivity · dimensions · bore\nreachability · sub-feature overlap ·\ndeclared-contact penetration depth"]
    Validate --> MoveQ{"Does anything move?"}
    MoveQ -- yes --> Sweep["Auto-triggered:\nstatic collision check,\nthen a full motion sweep"]
    MoveQ -- no --> Rules
    Sweep --> Rules
    Rules["Rules-enforcement gate\nevery rule's real verdict,\nnot a remembered checklist"]
    Rules --> Report(["Final report\nBOM · confidence tier · citations"])
```

## A check that did not run must not look like one that passed

Every check reports one of five outcomes, and each has a different next action:

| Outcome | Means | Next action |
|---|---|---|
| `PASS` / `FAIL` | ran; the answer is known | FAIL: fix the model |
| `not-applicable` | does not apply here (a declaration is absent) | add the declaration if it should apply |
| `inconclusive` | **ran and could not determine an answer** | fix the checker or its inputs; never read as success |
| `advisory` | ran, reports, does not gate | read it and judge |

Each run ends with a count, and the two non-success outcomes are called out separately:

```
COVERAGE: 6 passed, 3 failed, 7 not-applicable, 1 inconclusive, 1 advisory (18 checks reported).
  1 check(s) RAN AND COULD NOT DETERMINE an answer -- this is the one outcome that must never
  be read as success. Each one above says why.
  7 check(s) did not apply to this project -- each names the declaration or file it needs.
```

Measured on 11 real projects, the earlier two-valued model left **10 of 18 checks silent in
every project**: 89 `CHECK_RESULT` lines became 198, and 0 of 11 runs carried a coverage count
before, versus 11 of 11 after. A silent check is indistinguishable from a passing one, a failing
one, and one that does not exist.

The rule gate (`scad-check check-rules`) adds a **COVER** report: which rules never had their
antecedent fire, and whether they were the majority (`PERVASIVE`). A property whose trigger
never fires is a verification gap, not a success.

Each run also writes a signed receipt, `build/.validation_state.json`
(`scad-check receipt-sign`), which the stop hook below checks.

## What these skills actually verify

`scad-modeler`'s validation chain, in the order it runs (see
`scad-modeler/references/validation_decision_tree.md` for which check applies to which situation):

| Command | Catches |
|---|---|
| `assert()` in `params.scad` | design invariants; stops the render |
| `check-connectivity` | a part silently splitting into disconnected islands (mandatory, no declaration needed) |
| `check-dimensions` | overall envelope vs. a declared `EXPECTED_BBOX`, tolerance derived from `$fa`/`$fs`, not a flat percentage |
| `check-features` | a bore's actual flat-to-flat size, which a bounding box cannot see |
| `check-bore-reachability` | a bore that measures correctly at its seat but is sealed behind unbored material between the seat and the outside |
| `check-subfeature-overlap` | two sub-features overlapping inside one part's own `union()` |
| `check-collisions` | unintended interference, insufficient clearance, and declared contacts checked against real penetration depth and against touching in more than one disjoint region; a bounding-box broad phase keeps a 200-part assembly fast |
| `motion-sweep` | interference and clearance **through a full motion cycle**, with gear-tooth periodicity collapse, adaptive refinement near the tightest clearance, gear centre-distance and bevel-apex checks |
| `check-topology` | sealed or missing through-holes: mesh genus must equal a declared `EXPECTED_THROUGH_HOLES` |
| `check-fasteners` | every declared screw as a line through the positioned parts: head room, free shank, pilot, thread bite, crossing screws, bolt protrusion ≥ 2P past a declared nut; `mounts` fails a part bolted to nothing |
| `check-joint-graph` | a part with no declared joint (screw, press fit, glue, magnet) to the rest of the assembly |
| `check-behavior` | declared supports, clearances and movement across poses (`behavior.json`) |
| `check-sensitivity` | a hard-coded constant: re-renders with a declared parameter ×1.5 and fails if nothing changed |
| `acceptance` | acceptance numbers (bbox, hole count) approved by the user and locked by sha256, so the agent cannot "fix" the declaration instead of the part |
| `check-limits` | protected validation limits that need approval to change |
| `check-scad-lint` | rounded standard constants (EIA 44.45 mm) and computed dimensions with silent defaults |
| `check-margin-provenance` / `check-param-context` | assertions that ignore clearance terms, and shared parameters used without an assertion |
| `check-proportions` / `check-silhouette` | `openscad-organic`: proportions against a source table, silhouette IoU against a reference image |
| `check-intake` / `check-plan` / `check-assumptions` / `check-service-envelope` | the requirements spec, the architecture decision, unresolved critical assumptions, and service-envelope completeness |
| `check-dependencies` | which parameters and parts an edit actually affects |
| `check-fits` | ISO 286 fits between mating features: clearance or interference out of the declared range |
| `check-printability` | overhangs, thin walls, bridges, bed size, support volume, teardrop hints, sealed cavities (`--process sla/sls`), gaps between bodies printed together, thick sections |
| `check-strength` | `loads.json`: heat-set inserts, beams, hollow shafts, springs, snap-fit cantilevers, column buckling on the real mesh section, temperature vs. the filament's HDT; layer direction lowers the allowed stress |
| `check-stackup` | tolerance chains worst-case and RSS, ISO 286 links; a gap that can go negative fails |
| `check-relations` | declared design intent between parts (coaxial, coplanar, parallel, perpendicular, mirror-symmetric), measured on positioned meshes |
| `check-assembly-sequence` | a straight-line disassembly order exists |
| `check-metal-strength` | steel/aluminium fatigue (Marin factors, Goodman/Gerber/ASME), bolted joints, welds under combined load (Shigley ch. 6, 8, 9) |
| `check-fea` | `fea.json`: linear static FEA (Gmsh mesh, Rust solver): peak von Mises and deflection, accepted only when 3 mesh levels agree within 5 %; a singular fixed edge reports NOT CONVERGED instead of a number |
| `check-dynamics` | `dynamics.json`: mass, centre of mass and inertia from meshes + density; motor torque / actuator force for the declared acceleration and load against the datasheet with a safety factor; optional first natural frequency (modal FEA, 3 mesh levels within 5 %) |
| `check-step` / `import-step` / `export-step` | STEP solids against their STL; see [STEP geometry](#step-geometry) |
| `check-metal-dfm` | CNC inside corners narrower than the tool, deep holes, pockets beyond tool reach, undercuts, sheet-metal bend radius, flanges, reliefs, K-factor flat length and a DXF flat pattern, weld torch access |
| `check-drawing` | manufacturing drawing (DXF + SVG, three ISO views with hidden lines, optional section A-A, GD&T leaders, title block); every number is re-measured on the STL, a stale or edited drawing fails; `--bom` writes bom.csv |
| `slicer-oracle` | optional: slices with an external slicer CLI and reports where it needs support that `check-printability` passed |
| `references/metal_parts.scad` | ISO 4762/4032/7089 screws, nuts, washers, 60xx/62xx bearings, DIN 6885 keys, IPE beams, RHS tubes from cited tables; an unknown size stops the render |
| `check-rules` | runs the whole rules manifest and requires its output be cited before a final report; see `scad-modeler/references/rules_enforcement.md` |

A declared contact (a press fit, a gear mesh) is checked by **penetration depth in mm**, the
standard quantity in contact mechanics and robotics, not by boolean-intersection volume, which
cannot be compared to a linear mm spec without knowing contact area. A pair within its declared
depth range must also touch in exactly one contiguous region by default, so a separate structural
collision cannot hide behind the same range (`INCIDENTS.json`, 2026-08-19).

### Drawing dimensions

The drawing checker uses millimetres for mesh measurements and stack-up links. Set
`"units": "in"` at the top level of `drawing.json` to display decimal inches in SVG and DXF;
geometry stays in millimetres. With `"hole_dims": "ordinate"` on a part, grouped coordinates
share a label and draw extension lines from their hole centres. Run `scad-check check-drawing`
from the project directory, or pass `--drawing` and `--build-dir`.

### STEP geometry

Import closed STEP solids defined in millimetres with planar or cylindrical faces for mesh-based
checks. Foreign STEP surfaces need a build with `--features occt`, which uses OpenCASCADE
(LGPL 2.1 with exception) to triangulate unsupported surfaces. For multi-solid imports, the solids' axis-aligned bounds must be separated. Exporting an
STL preserves its triangular facets as STEP faces. To verify an export, compare it with the
original STL.

```sh
scad-check import-step --step part.step --output part.stl
scad-check export-step --stl part.stl --output exported.step
scad-check check-step --step exported.step --stl part.stl
```

To validate a native STEP part in a mixed assembly, place the STEP and a SCAD wrapper next to
each other in `parts/`. The wrapper names the STEP source and keeps the normal declarations:

```openscad
// STEP_SOURCE: plate.step
// EXPECTED_BBOX: [60, 40, 5]
// EXPECTED_THROUGH_HOLES: 4
module plate() {
    import(str(SCAD_STEP_DIR, "/plate.stl"));
}
plate();
```

`validate --all` prepares the declared STEP before rendering and checks the wrapper's STL
against the STEP. Use the wrapper's module in `assembly.scad` and place it there. The signed
receipt includes the STEP source hash.

## Stop gate (Claude Code, optional)

`scad-check hook stop-gate` refuses to let a Claude Code session end while a `.scad` file it
edited has not been validated in its current form (it checks the signed receipt in
`build/.validation_state.json`). A FAIL verdict does not block; it blocks at most once per stop.
Add to `~/.claude/settings.json`:

```json
"hooks": {"Stop": [{"hooks": [{"type": "command",
  "command": "/path/to/scad-modeler/bin/scad-check hook stop-gate", "timeout": 10}]}]}
```

`SCAD_STOP_GATE=0` turns it off for one session.

## Repository layout

| Path | What |
|---|---|
| `openscad-cad/`, `scad-modeler/`, `openscad-organic/` | the three skills (`SKILL.md` + `references/`) |
| `scad-modeler/rust/` | Cargo workspace: `scad-core`, `scad-mesh`, `scad-geom2d`, `scad-checks`, `scad-check` (CLI) |
| `scad-modeler/scripts/` | `setup_env.sh`, `setup_rust.sh`, `validate_scad.sh` (wrapper) |
| `scad-modeler/kit/`, `scad-modeler/gen/` | GenKit modules and schema |
| `scad-modeler/tests/` | regression suite: `fixtures/` (one real incident each), `genkit/` |
| `scad-modeler/templates/` | declaration file templates |
| `INCIDENTS.json` | every logged failure: symptom, root cause, fix, and the check that now catches it |
| `bench/` | performance measurements |
| `parity/` | records of the Python → Rust parity work |
| `.claude-plugin/` | plugin manifest and its one-plugin marketplace |
| `install.sh` | installer without the plugin system |
| `NEXT.md` | work queue and roadmap |

## Development

```sh
cargo build --release --locked -p scad-check --manifest-path scad-modeler/rust/Cargo.toml
OPENSCAD=$(command -v openscad) cargo test --release --locked --manifest-path scad-modeler/rust/Cargo.toml
SCAD_CHECK_BIN="${CARGO_TARGET_DIR:-scad-modeler/rust/target}/release/scad-check" bash scad-modeler/tests/run_all.sh
```

Each fixture is a self-contained `run_test.sh` that reproduces a real incident and asserts the
real outcome, including failures. A checker never observed failing is indistinguishable from
one that does not work, so every check has a fixture that must fail. CI runs fmt, clippy,
the Rust tests and the fixtures on Linux and macOS.

## Limits

Confidence tiers are documented in `openscad-cad/references/confidence-tiers.md`. These skills
aim for **Tier 5**, a motion-verified assembly.

[`docs/trust.md`](docs/trust.md) says what a PASS means, what it takes on trust, and which holes are known.

Motion checking proves the clearance between positions only for the pairs it reports as continuous.
Coupled motions and declared contacts are **sampled, not proven**: a narrow clash between two
positions can slip through. State the tier you rely on.

Not implemented, or only partly:

- **full assembly-sequence planning**: `check-assembly-sequence` only tries greedy straight-line
  disassembly; screwing, bending and multi-step paths are not planned;
- **FEA**: `check-fea` is linear static only (small displacement, isotropic, no contact,
  buckling, plasticity or fatigue; mesh from the faceted STL) and needs Gmsh;
  `check-strength` and `check-metal-strength` use closed-form formulas (each case lists what it
  does not model in `scad-modeler/references/validation.md`); creep is not modelled, and printed
  parts are anisotropic in a way generic values capture only roughly;
- **dynamics**: `check-dynamics` treats bodies as rigid (no damping, no transient, no nonlinear
  friction or backlash, no motor torque-speed curve); gravity torque is declared, not computed;
  modal f1 needs Gmsh; printed parts with infill weigh less than the solid mesh;
- **STEP**: the default importer reads planar and cylindrical faces; foreign surfaces (B-splines,
  cones, spheres, tori) need a build with `--features occt` (OpenCASCADE, LGPL 2.1 with exception)
  and are triangulated for mesh checks; STEP export writes the
  STL facets as faces, not a smooth B-rep;
- **only what is declared is checked**: loads, relations, tolerance chains and materials come
  from the user; an undeclared load or intent is not checked;
- **machine safety and certification**: no EN ISO 12100 risk assessment, EN ISO 13849 safety
  functions or CE conformity; a load-bearing or person-carrying machine still needs an
  engineer's review;
- **slicer as a gate**: `slicer-oracle` is an optional second opinion, not part of `validate`.

Tier 3 and above need a calibration profile: your printer and material's measured deviation.
Without one, geometry can be promised, but fit cannot.

## Support

The skills are free and MIT-licensed. If they saved you a failed print or a jammed gearbox, you
can support further work on [Ko-fi](https://ko-fi.com/altern92).

## License

MIT, see [`LICENSE`](LICENSE).
