# Notes for coding agents

Read this before changing code here. Each rule comes from a real mistake; the reference after it says where.
`NEXT.md` (ground rules, section 0) and `VISION.md` (direction) take precedence; do not edit them or `CHANGELOG.md`.

## Building and testing

- Rust only, no Python (`git ls-files '*.py'` stays empty). Linux and macOS only.
- Before you finish: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `OPENSCAD=$(command -v openscad) cargo nextest run --workspace --profile ci` (manifest:
  `scad-modeler/rust/Cargo.toml`), and `scad-modeler/tests/run_all.sh` with `SCAD_CHECK_BIN` set.
- Every behaviour change has a test that fails on the old code, plus a negative case that shows the check can fail.
- Exit codes: 0 PASS, 2 not checked, 3 FAIL, 4 usage, 5 inconclusive, 1 crash only. Not checked is never PASS.
- If a tool (OpenSCAD, Gmsh, CalculiX) is missing in your environment, say which checks you could not run. Never
  report a measurement you did not run.

## Projects that `scad-check validate --all` accepts

Start every new test, fixture or benchmark project from a copy of `scad-modeler/examples/minimal_fit/`. It passes
`validate --all` with exit 0; the test `example_minimal_fit_is_clean_and_each_agents_md_rule_is_load_bearing`
(`scad-check/tests/validate_cli.rs`) keeps it so and shows that breaking any of rules 1-5 below makes validate fail.

1. **Every `parts/<name>.scad` renders on its own.** Validate renders each part file by itself, so the file ends with
   a call of its module (`peg();`). A file that only defines a module renders nothing: `render=FAIL`.
2. **Every part declares what holds it:** an `attachments.json` entry or `// NO_RETENTION: <reason>`
   (otherwise `joints=FAIL`).
3. **Two or more printable parts need `behavior.json`** (otherwise `behavior=FAIL`).
4. **Every part declares its size checks:** `EXPECTED_BBOX` or `// NO_BBOX: <reason>`, and `EXPECTED_THROUGH_HOLES`
   or `// NO_THROUGH_HOLES_CHECK: <reason>` (otherwise `declarations=FAIL`).
5. **`clearance_mm` in a `joints.json` fit is diametral:** hole diameter minus peg diameter. For a hole of
   `d + 2*gap`, the clearance is `2*gap` and the true `gain` is 2.0. Pick the nominal parameter value in the middle
   of the allowed band, or the unseeded project already fails (`fits=FAIL`).
6. Each project's `joints.json` names its own parts and parameter; never copy a declaration file from another project.

## Geometry heuristics (feature discovery, pockets, bores)

- Build synthetic mesh fixtures the way OpenSCAD meshes look: walls of a stepped bore start at the shoulder, and
  facets come from `$fn` polygons. A fixture whose small wall spans the full height hid a bug that made real bearing
  seats and counterbores invisible (PR #123).
- When OpenSCAD is available, add one end-to-end check on a real render next to the synthetic one.

## Reference values and data

- A reference value must come from a source the author of the model did not produce: an analytic formula, a
  standard, a manufacturer datasheet or a measurement (`NEXT.md`, independent-evidence rule).
- Data handed to you in `codex-jobs/inputs/<task>/` (tables with `source`, `source_url`, `source_status`) is copied
  byte for byte. Never edit, add or "complete" values; a value without a source is left out and reported.
- Declarations written by an AI (`joints.json`, a declared `gain`, load cases, materials) are inputs to check, never
  evidence: with only declared data the result is NOT CHECKED, not PASS.

## Benchmarks and gates

- A gate script needs a self-test that makes it fail (for example by substituting a known-bad value) and must exit
  non-zero in that mode; an unconditional `exit` proves nothing.
- Compare against a clean baseline: run the unseeded project first and require it to pass before seeding defects.
- Variety means different geometry, size, axis or error direction, not the same project copied under new names.
