<!-- RAG-passport: file=references/validation.md | skill=scad-modeler | applies_to=[validation, gates, connectivity, bbox, holes, collisions, motion, bores, subfeature-overlap, printability, stackup] | version=2026-09-11 | source=split from SKILL.md section 7 (progressive disclosure, RAG T3) -->

## 3D diagnostic viewer

`scad-check view --result result.json [--result other.json ...] --out viewer.html [--root DIR]`
creates a self-contained offline HTML viewer from existing Validation Records. It displays each record's
verdict and measured value, colours loaded parts from those records, and draws a location bbox when a record
provides one. The viewer does not recompute verdicts. Geometry is resolved beneath `--root` (by default,
the result file's directory), checked against its recorded SHA-256, and omitted when it is stale, outside
the root, unreadable, invalid, or larger than 64 MB. Such cases are reported and make the command exit 2;
the HTML is still written. Malformed results or usage errors exit 4.

Records may include `location` with an optional `part`, a `geometry` path from `derived_from.geometry`,
and `bbox_mm` as two XYZ corners in millimetres. Locations are generated only where the checker already
has the relevant mesh region (currently collision overlap and overhang facets).
# Validation cycle — full reference

## Least-squares fits

The metrology least-squares practice sets are compared against the NIST Algorithm Testing System reference pairs
([NIST L2 Reference Pairs](https://www.nist.gov/document/nist-l2-reference-pairszip)). The suite covers 2D and 3D
lines and circles, planes, spheres, cylinders, and cones. Reference comparisons normalize direction sign; these
regression values validate algorithm behavior and do not establish measurement uncertainty.

## Pre-render complexity budget

`scad-check validate` checks `budget.json` before starting its full geometry render. OpenSCAD exports each selected part's evaluated CSG tree to a temporary `.csg` file; the gate counts boolean operations and maximum CSG nesting from that output. It also checks loaded STL triangle counts, part count, motion sample declarations, and JSON nesting depth where those inputs are available. An exceeded limit or unavailable CSG export is `INCONCLUSIVE` and prevents rendering; malformed `budget.json` is a usage error under the existing validate exit map.

The optional `budget.json` must be an object. Its recognized fields must be positive integers; unknown fields are rejected as usage errors. Missing fields use defaults:

| Field | Default |
|---|---:|
| `stl_triangles` | 10,000,000 |
| `csg_nesting_depth` | 512 |
| `boolean_operations` | 100,000 |
| `parts` | 10,000 |
| `motion_samples` | 1,000,000 |
| `json_nesting_depth` | 512 |
| `assembly_sequence_seconds` | 60 |

Example: `{ "boolean_operations": 2500, "csg_nesting_depth": 80 }`. A limit breach returns `INCONCLUSIVE` with validate exit 2 and stops further validation. `assembly_sequence_seconds` is a wall-clock limit for the assembly-order search: past it `assembly_sequence` is `INCONCLUSIVE` (the other checks still run), so a slow machine can change that verdict but never to PASS. These are workload caps, not geometry correctness limits. Raising a cap permits more input complexity; it does not establish that the model is correct.

## Result JSON and `joints.json` fit parameters

The hidden global `--result-json <path>` option writes the command's structured result
envelope to the given path. It is intentionally omitted from individual command help;
the MCP server uses it to capture child results without parsing human-readable output.

The result envelope follows the frozen `scad-modeler/schema/result.schema.json` contract.
`schema_version` is `1.3`; the defined fields and their meanings are stable. Its required
top-level fields are `schema_version`, `command`, `exit_code`, `verdict` and `records`.
Command-specific fields such as `data`, `requirements` and `timings` are optional. A minor schema
version may add optional fields only. Removing or renaming a field, changing its meaning
or type, making an optional field required, or tightening what existing valid files accept
requires a major version. Readers accept unknown optional fields and retain a compatibility
path for `0.1` receipts. Validate results include optional `timings`: `total_s`,
`render_total_s`, and a `gates` object keyed by each announced gate. Each gate reports `wall_s`
and whether cached work was reused. `wall_s` is the time since the previous gate was announced, so
work done ahead of a gate (parallel pre-renders) is counted at the first gate announced after it.
`render_total_s` and each gate's `render_s` are summed OpenSCAD process seconds (every call through
the process runner, including the CSG budget export and behavior renders); parallel renders add up,
so they can exceed wall time.
These are elapsed wall-clock measurements and never affect a verdict or cache key. Timing data is
added to the `--result-json` output after the signed receipt is written, so receipts and their
signatures do not include it. Validate's text output adds one `TIMINGS:` summary line.

**MCP `isError` (3.0).** `scad-check mcp` returns the same envelope for every tool call; the field `exit_code`
in it is the command's exit code. The MCP result flag `isError` is `true` only when the call itself went wrong:
exit 4 (usage: a rejected or wrong argument), a child that crashed or wrote no envelope, or a timeout. It stays
`false` for FAIL (3), not checked (2) and inconclusive (5), which are results of a check that ran, and for
validate's own exit 1 (a FAIL of the project). A client reads `verdict` and `exit_code` for the result and uses
`isError` only to tell a failed call from a finished check.

Validate caches per-part checker verdicts and the assembly-level collision, contact geometry,
assembly sequence and motion sweep verdicts under `build/.cache/verdict`. Both caches are keyed by
the checker build identity: the git commit the `scad-check` binary was built from (a dirty tree or
a build without git uses the SHA-256 of the running executable), so a rebuilt checker never reuses
verdicts of an older one. A per-part entry is keyed by the checker, the STL bytes, the part's SCAD
include closure, every other file that checker reads (the `// SILHOUETTE:` reference images; for
sensitivity every `.scad` beside the part, which name the dependent parts of a FAIL) and the
OpenSCAD identity. Assembly entries are
keyed by the sorted positioned STL paths and bytes, the declaration/source files each checker
reads (including the absence of optional declarations) and its settings;
the motion sweep key also includes `libs.lock`, the OpenSCAD identity and the BOSL2 it resolves
(`BOSL2/std.scad`, `BOSL2/gears.scad` and every file they include, plus `OPENSCADPATH`), because the
sweep renders BOSL2 gears; without a resolvable BOSL2 the sweep is not cached.
In both caches only PASS, FAIL and not-applicable outcomes are stored and reused; usage errors,
inconclusive and degraded outcomes, and any outcome with a step that OpenSCAD timed out on, are
recomputed. An entry is stored only if its key is unchanged after the checker ran (an input saved
during the run is not cached). Records name the checker as `checker_version`
`<scad-check version>+<build identity>`; a receipt (`skill`) or an approval made by another build
reads as made by another checker.
`SCAD_NO_CACHE=1` disables both verdict caches.

Part renders are cached beside the mesh (`build/.cache/<part>.stl` holds the key and the mesh
SHA-256). The key hashes (length-prefixed) every file of the resolved `include`/`use` closure,
library files too, plus the OpenSCAD identity, backend and `-D` values. It is recomputed after
OpenSCAD runs and the record is stored only if it is unchanged. Before reusing a render, validate
checks whether a dynamic primitive (`rands` without a numeric-literal fourth argument as seed,
`text`, `textmetrics`, `import` or `surface`) can run from the part's top-level code, its `-D`
values or a called module/function, including parameter defaults. Uncalled library helpers do not
disable reuse. `include` executes library top-level code; `use` imports definitions, and its
top-level assignments (and the files it includes) are evaluated when an imported module or
function runs, so they are checked too. Unbalanced or ambiguous source disables caching. Function
literals passed as arguments or bound in a `let` are followed when their body is statically
available; an unresolved call target or function value disables caching. For example, BOSL2's gear
path reaches `vnf_vertex_array()`'s unseeded `rands()` only under `style == "random"`; a
statically propagated `style="default"` keeps that branch unreachable, while an unknown style (a
variable, a string with escapes) disables reuse. `SCAD_DEBUG_RENDER_CACHE=1` prints the hashed
inputs (`RENDER_CACHE_INPUT`) and why a part is not cached (`RENDER_CACHE_WHY`).

## CLI semver policy

## Parameter variant exploration

`scad-check variants --project DIR --grid FILE` retains the full-factorial grid format. For reproducible exploration,
`scad-check variants --project DIR --sample lhs --ranges FILE --seed N --budget K` reads the top-level `params` object and
`max_variants` cap from JSON. Continuous parameters use `{ "min": 1.0, "max": 2.0 }`; each run shuffles the K
strata and samples once uniformly inside each stratum. Integer ranges add `"type": "integer"`; the sampler treats
each declared integer as an equal-width bin centered on that value, then samples the stratified continuous range
from `min - 0.5` through `max + 0.5` and maps each sample to its containing integer bin. Thus when the budget equals
the number of integer values, every value appears once. Enumerated parameters use a non-empty literal array; a
stratified uniform point is mapped proportionally across the entries, so when K exceeds the number of entries some
entries repeat. Validation setup errors (including an invalid project, define, or project specification) exit as
usage errors; per-variant validation failures retain their reason and verdict bucket. Any verdict other than PASS
cannot be reported in the PASS bucket; a FAIL in any check takes precedence over missing or inconclusive checks.
SplitMix64 with the supplied 64-bit seed makes the list deterministic. `--sample` and `--grid` cannot be combined;
`--budget` must be between 1 and `max_variants`. Reports include sampler, seed, budget and parameter values.
INCONCLUSIVE results remain PROVISIONAL with their validation reason; only PASS variants can be ranked as PASS.

Variant validation runs cheap gates before expensive gates. Cheap: `render`, `dimensions`, `collisions`,
`connectivity`, `topology`, `features`. Expensive: `fea`, `assembly_sequence`, `wear`, `mechanics` (motion sweep),
`metal` (fatigue, bolts, welds). Unclassified gates retain their ordinary validation behavior. A cheap FAIL rejects
the variant and records applicable expensive gates as `SKIPPED`; `--no-cascade` on `variants` runs every gate for audits.
Plain `validate` does not enable the cascade.

The checked-in `schema/cli-surface.json` snapshot freezes the public `scad-check` command
names, each command's long flags and whether each flag takes a value, plus its exit map.
Removing or renaming a command or flag, changing whether a flag takes a value, or changing
an exit code is a breaking change and requires a major version. Adding a command or an
optional flag is additive: update the snapshot and bump the minor version. A patch release
may fix implementation defects while preserving this surface and its documented meanings.
The `cli_surface` integration test rebuilds the surface from the binary and rejects either
kind of unrecorded change; set `UPDATE_CLI_SURFACE=1` when running that test to regenerate
the snapshot through its helper.

For `joints.json` contacts, optional `param` names the `params.scad` scalar that controls
the fit. Optional `gain` is the declared linear change in clearance, in millimetres per
unit of that parameter. `check-fits` reports the current parameter value, dependent parts,
and the estimated parameter interval satisfying the declared clearance target and
tolerance. The interval follows `|C + gain * (p - value) - want| <= tol`; `gain` must be
finite and nonzero. These fields are diagnostic only: the estimate is marked ESTIMATED
and does not change the fit verdict. Without a readable value, measured clearance, or
valid gain, the allowed interval is omitted.

Moved out of `SKILL.md` §7 on 2026-09-11 (progressive disclosure: the run order and
what each gate catches stays in SKILL.md; the reasoning history, exact declaration
fields, tolerances and edge cases live here). **Nothing was removed** — this is the
verbatim former §7 body.

Read this when: a gate fails and you need the cause; you are declaring `joints.json` /
`bores.json` fields (`expected_bounds`, `forbidden_regions`, `derivation`,
`multi_region_ok`, `joint_type`); you need tolerance derivations or exit-code
semantics; or you are deciding whether a check is wired into `validate_scad.sh` or
manual.

## Contents

| Gate | Wired into `validate_scad.sh --all`? |
|---|---|
| the native Rust implementation (legacy implementation modules, OpenSCAD, included libraries and their `libs.lock` versions; `env=FAIL` → exit 5, nothing else runs) | yes, always first |
| the native Rust implementation (Claude Code Stop hook, when registered in settings -- the installer warns if it is not: a session that edited a `.scad` cannot end until `build/.validation_state.json` holds that file's current sha256; README → Stop gate) | no, runs when the session ends |
| Analytic pre-flight (`assert()` in params.scad) | yes |
| `scad-check check-assumptions` (calculations.md Criticality) | yes, opt-in by file |
| `scad-check check-service-envelope` | yes, opt-in by file (no file = SKIP, not PASS) |
| `scad-check check-connectivity` | yes, always; an enclosed cavity is FAIL unless `// EXPECTED_CAVITIES: N` matches (P23) |
| `scad-check check-dimensions` (EXPECTED_BBOX) | yes; the declaration is required (`declarations`, P15), or `// NO_BBOX: <why>` |
| `scad-check check-features` (EXPECTED_HOLE) | yes, opt-in by declaration |
| `scad-check check-topology` (EXPECTED_THROUGH_HOLES) | yes; the declaration is required (`declarations`, P15), or `// NO_THROUGH_HOLES_CHECK: <why>` |
| `scad-check acceptance check` (`acceptance`, P5) | yes, when acceptance.json exists: FAIL if unapproved, changed after approval, or a part declares other numbers |
| `scad-check check-joint-graph` (`joints`, P4) | yes, 2+ printable parts: FAIL when a part is in no joints.json contact and no attachments.json entry (`part`/`to`) and has no `// NO_JOINT: <reason>` |
| `scad-check check-joint-graph --geometry` (`contact_geometry`, P26) | yes, after the positioned render when joints.json or attachments.json exists: every contact pair and attachment `part` → `to` must name real parts exactly and their positioned meshes must be within 1 mm (a declaration alone let a shelf 110 mm above its base pass) |
| `scad-check bore-candidates` (P3) | no, a generator: every subtracted cylinder from the CSG tree as a bores.json entry, for you to prune |
| `scad-check check-sensitivity` (`sensitivity`, P13) | yes, opt-in by `// SENSITIVE_TO: param`: re-renders with param x1.5, FAIL when bbox and volume do not change (a hard-coded number) |
| `scad-check check-proportions` (`proportions`, P6) | yes, opt-in by `// PROPORTION: z/x = 2.6 +- 0.05` (terms x, y, z, `w_x@F`, `w_y@F`): FAIL when a ratio is outside its tolerance or a line is unreadable |
| `scad-check check-silhouette` (`silhouette`, P6) | yes, opt-in by `// SILHOUETTE: front ref.png >= 0.85`: IoU of the projected outline vs a cut-out reference, each normalised to its own bbox; needs Pillow |
| `declarations` (in validate_scad.sh) | yes, every printable part: FAIL when it declares neither the size nor the through-holes (or their NO_ form with a reason) |
| `scad-check check-scad-lint` (computed defaults, rounded standards) | yes, always |
| `scad-check check-collisions` | yes, whenever `assembly.scad` exists (declaration optional — was gated on `joints.json`, a chicken-and-egg) |
| `scad-check motion-sweep` | yes, when motion declared |
| `scad-check check-limits` (`limits`, P25) | yes, always: SKIP without `limits.lock`; FAIL when any gate limit was loosened or removed, or a new `NO_*` opt-out appeared — see § Protected limits |
| `scad-check check-stackup` (`stackup`, P45) | yes, always: SKIP without `stackup.json`; checks declared tolerance-chain gaps by worst case or RSS against min/max |
| `scad-check check-behavior` (`behavior`, P23) | yes; required (FAIL when absent) for `assembly.scad` with 2+ printed parts, and every printed part must be a body (P26): HOLDS / MOVES / STANDS over a pose grid, parts AND vitamins — see § Assembly behaviour |
| `scad-check check-bore-reachability` | yes, opt-in by bores.json |
| `scad-check check-attachment` | yes, opt-in by attachments.json |
| `scad-check check-subfeature-overlap` | yes, opt-in via `// SUBFEATURES: a, b, c` (2+ names) — renders each solo through the part file's guarded `SUBFEATURE` switch, per part |
| `scad-check check-printability` | **no** — manual, standalone |
| `scad-check check-intake` (`intake`) | yes, when `design_manifest.json` exists (S-4, 2026-11-01); `requirements.json` alone stays SKIP (GenKit generator input, another schema) |

**`scad-check check-subfeature-overlap` was written and tested but never fed.** It needs the
sub-features exported SOLO, before `union()`, and nothing in the workflow produced such
exports — so it reported SKIP in every project (0 of 11 declared the input) while
this file listed it as "manual". The template and `validate_scad.sh` now produce them: add
`// SUBFEATURES: a, b, c` to a part file, give each name its own module and a guarded
`SUBFEATURE` dispatch, and the check runs per part. Run it PER PART, never across
parts — sub-features live in their part's local coordinates, so comparing two
different parts' sub-features reports meaningless overlap (measured: 196779 mm³
between `base.stl` and `frame_module.stl` that way).
| `scad-check check-dependencies` | **no** — on-demand analysis (`--change`), not a gate |

**Every `--all` run writes `build/.validation_state.json`** — when it ran, the verdict, the five
coverage counts, and a SHA-256 per source file. Two things depend on it: a validated
project and a never-validated one were previously indistinguishable by inspection, and a
digest per source is what separates "this was validated" from "this was validated before
someone edited params.scad". The run also names its own next command in the last line of
output, because that instruction lived 600 lines into SKILL.md and was skipped.
Regression: `tests/fixtures/run_leaves_trace/`.

**Every row above emits a `CHECK_RESULT` line on every run**, including the ones that
do not run. The status vocabulary is **five-valued, not a boolean**, following
SARIF's `result.kind` (pass / fail / notApplicable, plus `open` for "could not
determine"), TTCN-3's five-value `verdicttype` (`inconc` and `none` are
verdicts, not annotations) and pytest's exit 6 for "no tests collected":

| Status | Meaning |
|---|---|
| `PASS` / `FAIL` | ran; the answer is known |
| `SKIP` | does not apply to this project — the reason names the missing declaration or file |
| `INCONCLUSIVE` | **ran and could not determine an answer**: assembly.scad's MODE switch broken, fewer than 2 positioned parts, STLs unreadable |
| `ADVISORY` | ran and reports, but is not a gate |

An `INCONCLUSIVE` must never be read as success and must never be collapsed into
either `SKIP` or `FAIL` — the next action differs: fix the checker or its inputs,
not the model. `scad-check check-rules` reports it as its own `[INCONC]` verdict and keeps the
run non-green. Before 2026-09-12 all three non-passing cases printed as one `SKIP`,
and `scad-check check-printability` — which RUNS and flagged 4 of 4 real parts — carried that
label, which is a false statement about the tool.
`scad-check check-dimensions` report surfaced **3 previously invisible bbox failures**
(`nas_post`, `post`, `side_panel` in `server_rack_modular_v4`) that had been
firing silently on every run.
| load / strength | `scad-check check-strength` (`strength`, P24): declared heat-set insert holes and `loads.json` beam cases only; no FEA, torsion, fatigue |

---

```bash
bash scripts/validate_scad.sh --all
```

This renders every `.scad` file it finds under `parts/` plus `assembly.scad`,
checks the OpenSCAD install, and fails loudly on an empty STL — see the script for
exact flags (`--hardwarnings`, `--check-parameters=true`,
`--check-parameter-ranges=true` are all confirmed-real flags on the installed
OpenSCAD build, verified via `--help`).

**Before any part is rendered, it runs an analytic pre-flight gate** (added
2026-08-21): every `assert()` in `params.scad` gets evaluated at near-zero
cost (no real geometry, just a trivial placeholder solid so OpenSCAD doesn't
treat a definitions-only file as an empty-object failure). This exists
because the single most expensive class of defect found across every
project this skill has been used on was **purely algebraic** — two circular
features' outer radii summing to more than their actual center distance
(`r1 + r2 > center_distance`) — something one `assert()` line catches for
free, instead of requiring a full render, mesh export, collision analysis,
and human interpretation to discover after the fact (a real case took 12
validation rounds). **Write an `assert()` in `params.scad` for every
geometric relationship you can bound in closed form** (two circles: sum of
radii vs. center distance; two boxes: interval separation on at least one
axis; coaxial parts: axial clearance) **before writing the geometry that
depends on it** — this is not optional bookkeeping, it is the cheapest check
in the entire chain and it runs first.

Before any of that, it also runs two **project-level** gates (once, not per
part), both opt-in by file existence: `scad-check check-assumptions` fails if
`calculations.md` has any `Criticality: Critical` row in its decisions log
(§0.5/`references/planning.md`) still unresolved, and
`scad-check check-service-envelope` fails if a `service_envelope.md` exists with a
blank field. These target "unverified initial assumptions" and "service-load
mismatch" specifically — research (2026-08-19) found these to be the two
most evidence-backed root causes of real mechanical failures, and nothing
else in this chain checks either one, since every other check validates
geometry *against* the calculation table, not whether the table's own inputs
were right.

It also runs a **connectivity check** on every part, by default, with no
declaration needed: a single printed part must render as one connected
solid. A fix to one collision can silently break contact between two OTHER
features that used to touch — a leg widened to clear a gear teeth can lose
contact with the disc it was supposed to hold up, while the overall bounding
box and every other check still passes clean (`INCIDENTS.json`, 2026-08-19).
`scad-check check-connectivity` catches this via the Rust mesh engine's connected-body
count; declare `// EXPECTED_BODIES: N` only for the rare part that's
genuinely meant to be more than one disconnected solid in one STL.

**Read the valid-solid split, not just the body count.** `scad-check check-connectivity`
reports how many components are actually printable solids, because "N bodies" is
not the same finding as "N solids". Two real cases: a knurled knob whose pattern
never merged reports **3122** components of which only **48** have volume; four
rack panels report **5** components of which **1** is a solid and the other four
are zero-volume `4.6×1.7×4.6` shells left behind by a magnet-pocket
`difference()`. In both the raw count alone is misleading — the first looks
like a 2-body part if you ask the wrong property, and the second looks like a
genuinely split part when it is a boolean artifact. **Fix the boolean rather than
declaring `EXPECTED_BODIES`** when the extras are degenerate shells
(`INCIDENTS.json`, 2026-09-12).

### `// PREVIEW_FILE` — for a file that is not a printable part

A file under `parts/` that renders several variants **side by side** for a human
to compare is not one printed part: its bounding box is the box of the whole
arrangement and its "bodies" are the loose variants. Running the geometry checks
on it anyway produces a standing false FAIL on every run — and a check that cries
wolf every run is how a real FAIL gets trained into background noise.

```openscad
// PREVIEW_FILE: renders the 2U and the 1U post 12mm apart for comparison
```

With that line, `validate_scad.sh` skips connectivity, `EXPECTED_BBOX` and
`EXPECTED_HOLE` for that file and counts it in the run's
`INFO: N file(s) declared PREVIEW_FILE` line. The **render still runs** — a
preview that stops compiling is still an error. Measured on
`server_rack_modular_v4`: 16 FAIL lines → 13, and v8: 5 → 3, with every
remaining FAIL a real one (`INCIDENTS.json`, 2026-09-12).

Do **not** use it to silence a genuine multi-part file. If a file renders two
*different* printable parts (e.g. `nas_bay.scad` renders `nas_floor()` and
`nas_deck()`), that is a structural question — split the file or declare
`EXPECTED_BODIES` — not a preview.

It also runs a **bounding-box check** on any part that declares one, catching
the failure mode visual inspection alone misses: a part that renders and
*looks* right but is subtly the wrong size. Declare it in the part file, next
to the part's own dimension variables:

```openscad
// EXPECTED_BBOX: [40, 20, 15]
// EXPECTED_BBOX_TOL: 0.01     // optional: tightening-only (mm or [tx, ty, tz])
```

`validate_scad.sh` greps for that comment and, if present, runs
`scad-check check-dimensions --stl <rendered.stl> --scad <part.scad>`. The
tolerance is **derived from the model's own facet resolution**, not fixed: per
axis it is `max(tessellation bound, 0.005mm)`, with `$fn`/`$fa`/`$fs` read from
the part file and one level of its `include`s. Because the derived bound assumes
the worst case that the entire axis extent is one faceted circle (at `$fn=64` a
180mm part gets ~0.22mm of slack), parts whose outer extents are planar or
axis-aligned circles with `$fn % 4 == 0` can declare `// EXPECTED_BBOX_TOL: 0.01`
(genkit's `scad-check emit-part` writes this automatically); the effective tolerance is
`max(min(declared, derived), 0.005mm)` so a declaration can only tighten the
gate, never loosen it. The former flat
`max(0.3mm, 1%)` was not a tessellation tolerance at all — at `$fa=2, $fs=0.3`
the real mesh error is ~0.003mm at Ø20 and ~0.030mm at Ø200, so it was 10–65×
too loose and would pass a part that was genuinely the wrong size. Pass
`--abs-tol/--rel-tol` to opt back into a flat tolerance for a part whose
declared bbox is deliberately a rounded nominal. No `EXPECTED_BBOX` = skipped.

A `minkowski() { ...; sphere(...); }` fillet adds its own term on top of that
bound: `2*r*(1-cos(pi/n))` at the **sphere's** radius and facet count, from
`scad_tessellation.minkowski_sphere_deficit()`. The radius resolves when it is
`r = `, `d = ` or positional, written as `+ - * /` and parentheses over number
literals and top-level scalars of the part or a file it `include`s (one level;
those scalars can be computed from each other the same way). The facet count
comes from the sphere's own `$fn`/`$fa`/`$fs`. The file's global values fill in
only when the `minkowski()` is top-level code. Anything else is **skipped, not
guessed**: function calls, module parameters or names rebound in the enclosing
module, `use`d files, `cylinder()`/`circle()`, a sphere inside a child module.
A skipped sphere adds 0, so the part keeps the tight tolerance.

**A bounding box is nearly blind to the error that actually breaks fits.**
OpenSCAD puts a polygon vertex at angle 0 (verified in upstream
`primitives.cc`), so the bbox touches the ideal radius on any axis where a
vertex lands — it sees the envelope, not the inscribed-polygon *across-flats*
deficit that makes a bore too tight. Green bbox check ≠ the bearing will seat.

For round fit-critical features, declare them and let them be measured:

```openscad
// EXPECTED_HOLE: [0, 0, 5, "Z", 8.0]   // axis point, axis, target across-flats Ø
```

`validate_scad.sh` then runs `scad-check check-features`, which slices the mesh
perpendicular to that axis and measures the shortest distance across the bore —
the dimension a shaft actually binds on. Default tolerance 0.05mm. It also
reports across-corners, and when a hole is short flat-to-flat while correct
across corners it names the cause: inscribed-polygon undersizing rather than a
wrong parameter.

How much this matters is entirely a function of facet resolution, which is why
it's worth checking: a Ø8 hole is undersized by 0.006mm at `$fa=2, $fs=0.3` —
negligible — but by **0.233mm at OpenSCAD's defaults**, which is a failed fit
that nothing else in this chain notices. Fix it with `true_hole_d()` from
`openscad-cad/references/patterns.scad` (Pattern 0) or by setting `$fa`/`$fs`
finer. See `references/tolerances.md` for which error layer is corrected where —
this is the CAD layer only, and the printer's own hole bias sits on top of it.

For assemblies of 3+ parts, also run interference/clearance checking:

```bash
scad-check check-collisions --min-clearance 0.3 \
    --expected-contacts joints.json build/*.stl
```

It distinguishes three verdicts rather than one boolean, because "do they
overlap?" is the wrong question for a printed assembly:

- **Unintended interference** — overlap with nothing declaring it. Fail. If
  the overlap/gap is very shallow (within `--touch-tolerance`, default
  0.05mm) it's reported instead as **candidate intentional touch** — still
  a fail, but with a ready-to-paste `joints.json` stub, since this shape
  is often a benign design touch (a clamshell split line) that was
  correctly reasoned about but never formalized as a declaration
  (`INCIDENTS.json`, 2026-08-18/2026-08-22). A gap just past that, up to
  `--near-miss-tolerance` (default 0.2mm), is a non-fatal **near miss**
  note instead — that band is more often a real design sensitivity than a
  benign touch, so it's surfaced, not auto-suggested. Both are checked
  unconditionally, not only when `--min-clearance` is passed.
- **Insufficient clearance** — no overlap, but a gap below `--min-clearance`.
  Two parts 0.02mm apart pass a pure overlap test and fuse in the print, so
  without a threshold the check is close to meaningless. Default is 0 (overlap
  only); set it to something the process can actually resolve.
- **Intentional contact** — press fits, snap fits and threads are *supposed* to
  overlap. Declare them in `templates/joints.json` and they are range-checked
  by penetration depth (mm, matching the units `expected_interference_mm` is
  written in) instead of flagged; an undeclared overlap still fails, and a
  declared press fit whose parts don't touch fails too. A pair within range
  is ALSO required to touch in exactly one contiguous region by default — a
  max-over-all-contact-points depth can't tell a legitimate contact zone from
  that same zone plus a separate, unrelated structural collision hiding
  behind the same declared range; confirmed live, not hypothetical: a
  declared gear-mesh contact's overlap split into 7 disjoint regions, one
  entirely outside the meshing feature's own extent (`INCIDENTS.json`,
  2026-08-19). Add `"multi_region_ok": true` on the contact entry only for a
  joint that genuinely touches in several places on purpose (a splined
  shaft, say) — but that only bounds the *count* of regions, not *where*
  they are. For a stronger "contact witness" authorizing only the specific
  location the declaration's own derivation describes, add
  `"expected_bounds"` (added 2026-08-21): an assembly-space bounding box
  every detected region must fall inside, regardless of `multi_region_ok`
  or how many regions there are — a region outside it fails as
  `UNAUTHORIZED CONTACT REGION` even for an otherwise-in-range pair. The
  negative complement is `"forbidden_regions"` (also added 2026-08-21): a
  list of assembly-space boxes a contact must *never* touch, for when the
  legitimate zone is awkward to bound tightly but a specific nearby feature
  must stay untouched regardless of the legitimate zone's shape — checked
  first, failing as `CONTACT IN FORBIDDEN REGION`. `expected_bounds` and
  `forbidden_regions` are independent and combinable. Also since 2026-08-21:
  **`"derivation"` is required whenever `expected_interference_mm` is
  declared** — a non-empty, human-written trace back to the source
  parameters/formula the range came from. A hand-typed range with no stated
  origin is exactly how a wrong declaration goes unnoticed (confirmed in
  this skill's own example project: an initial range was copied from an
  unrelated test fixture rather than derived from the actual gear
  geometry).

Exit codes: `0` pass, `2` degraded (a mesh wasn't watertight, or a declared
interference couldn't be measured — treat as *not checked*, not as pass), `3`
fail, `4` usage error. The non-watertight case previously printed a warning and
carried on while claiming otherwise in its own docstring; FCL results on a
non-watertight mesh aren't trustworthy, so it now changes the verdict. Use
`--strict` to make it a hard fail.

This is **one static pose**. For anything that moves, sweep it:

```bash
scad-check motion-sweep --joints joints.json build/*.stl
```

When one part is moved by two or more motions (an XY stage, a slide that also turns), the motions are also checked
together. PASS then needs a proof for every combination, not only for sampled positions: cells of the combined range
are halved until the measured clearance exceeds the most the parts can approach inside the cell. A real clash or a
clearance below `min_clearance_mm` is FAIL (3); a gap too small to prove within the position limit is INCONCLUSIVE (5)
and names the pair and the place. A declared contact without `min_clearance_mm` touches by design, so it is only
sampled on a grid, and the report says so; with more than 8 motions that grid cannot vary them all: INCONCLUSIVE (5).

Add a `motion` block to the same `joints.json` (see `templates/joints.json`):
each driver gets an axis, an origin, and a `ratio` — its motion per unit of the
sweep parameter. **Meshing external gears turn opposite ways, so one ratio is
negative**; getting that sign wrong produces a sweep that proves nothing.
Checked automatically since 2026-09-04: for a declared `gear_mesh` contact
whose both parts are also drivers in the same motion block, `scad-check motion-sweep`
refuses to sweep at all unless the ratios have opposite, nonzero signs —
opt out a genuine same-direction (internal/planetary) mesh with
`"joint_type": "internal_gear_mesh"`.

Give `teeth` on every revolute driver and the sweep collapses to one tooth
pitch — 18° instead of 360° for a 20-tooth gear, a 20× saving — applied only
when every driver agrees on the period, which happens exactly when the gears
really mesh. Declared contacts stay exempt: a press fit is meant to touch.

A coarse pass is followed by fine re-sampling around the tightest position,
because that is where a clash narrower than the step hides. In testing this
mattered: on a swinging arm the worst clearance was not at the obvious 0° but
at 354.5°, where the arm's *corner* passes nearer than its flat end, and only
the refinement pass found it.

**This is sampling, not proof.** A clash narrower than the step and far from the
global minimum can still be missed. Lower `--step-deg` before concluding a
design is clear, and never widen `min_clearance_mm` to make a failure go away.

**None of the above proves a bore is actually reachable from outside the
part.** `body_count==1`/`is_watertight==True` both report clean for a
bearing/shaft bore that is a fully enclosed internal cavity — a sealed
tunnel with no path to any exterior surface — because an enclosed void is
still one connected, perfectly valid watertight shell.
`scad-check check-features` also reports clean, since it correctly measures the
bore's diameter wherever it's told to probe, regardless of whether that
location can be reached from outside. This is a real, confirmed failure
mode, not a hypothetical: a gearbox frame with three bearing towers built
as a cylinder with a bore drilled perpendicular through its own center
axis passed every check above while every one of those three bores was
sealed behind ~8mm of solid, un-bored material — the part was completely
unassemblable and nothing in this chain said so (`INCIDENTS.json`,
2026-08-19, "bearing bores never reached the tower's true exterior
surface").

For any bore/pocket meant to receive a bearing, shaft, or fastener
**from outside the part after printing**, verify the path is actually
open — a point-containment scan along the bore's own axis, from well
outside the part to the seat position, checking that every sampled point
is NOT inside the solid. `scad-check check-bore-reachability` does this:
declare each bore's axis segment (a far-outside start point, the real
seat position as `end`) in a project-root `bores.json`, and
`validate_scad.sh --all` picks it up automatically once that file
exists, checking every rendered part STL. Manually:

```bash
scad-check check-bore-reachability --bores bores.json build/*.stl
```

A wall centered exactly on a perpendicular tower's own axis is the
specific geometry that hides this: reaching the tower's true (curved)
exterior takes the tower's *full radius*, not a small fixed buffer, and a
bore that stops short leaves an enclosed cavity that every check above
calls clean. Do this for every bearing/shaft entry point declared in
§4.5, not just the ones that look tight in a render.

**Also not checked by anything above: overlap BETWEEN sub-features
inside the same single part.** `scad-check check-collisions` only ever compares
separately-exported STLs against each other — by the time two named
sub-modules (a tower, a wall, a boss) are `union()`-ed together and
exported as one part, they no longer exist as distinguishable objects, so
an overlap between them, however large, cannot be flagged: `union()` of
two overlapping solids is still one valid, watertight, single-body shell.
Confirmed: a bearing tower overlapped an unrelated motor-mounting cradle
in the same part by 419mm³, invisible through several rounds of "all
green" validation because both were part of one part's `union()`
(`INCIDENTS.json`, 2026-08-19).

For any part assembled from more than one named sub-module (a tower next
to a wall, a boss next to a cradle, ribs near a boss), export each
sub-module as its own solo STL (same local coordinate system, pre-union)
and check every pair with `scad-check check-subfeature-overlap`:

```bash
scad-check check-subfeature-overlap sub_features/*.stl
```

Skip a pair only when the overlap is an intentional fusion (e.g. a boss
meant to blend into the tower it mounts on) — declare that explicitly with
`--exempt fusions.json`, the same way `joints.json` declares intentional
contact between separate parts in `scad-check check-collisions`, rather than
silently excluding it. The native mesh boolean engine measures overlap volume; without boolean support it reports degraded,
not passed. Not wired into `validate_scad.sh` — solo sub-feature export is
an extra step the part file's author adds deliberately, the same way
assembly-positioned exports are a prerequisite for `scad-check check-collisions`,
not something the normal per-part render produces on its own.

Load and strength: only what `scad-check check-strength` (P24) is given, see § Static strength;
anything not declared there is still unchecked. FDM printability specifically — minimum wall thickness,
unsupported overhang — now has a standalone check (added 2026-08-22,
after independent research confirmed real precedent for both as
pre-slicing, mesh-based checks: face-normal-vs-build-axis for overhang,
ray-cast local thickness for walls):

```bash
scad-check check-printability --stl build/part.stl
```

Not wired into `validate_scad.sh --all` — new and not yet battle-tested
at scale, and its wall-thickness measurement has a confirmed, documented
edge case (a thin-wall reading near a sharp edge on a solid, tapered
feature — e.g. a flat cap's rim meeting a steeply sloped side — can be a
measurement artifact of that specific edge geometry rather than a real
thin wall; confirmed reliable on genuine shell/enclosure geometry, where
it measured a real 2mm wall exactly). Minimum FEATURE size (as opposed to
wall thickness) is deliberately NOT checked — the same research found no
real precedent for a pre-slicing algorithm for that specific case; most
real tools defer it to the slicer itself.

**Print orientation search.** `check-printability` judges one `--build-axis`; `orient-print`
tries many and ranks them with the same analysis:

```bash
scad-check orient-print --stl build/part.stl [--profile fdm_generic | --profile-file f.toml] \
  [--candidates 26] [--top 5] [--bed 220,220,250]
```

Candidates are the six axis directions, then the normals of the largest flat areas of the mesh
(faces grouped by normal), each more than 1 degree from the earlier ones, up to `--candidates`;
the order is deterministic and candidates run in parallel. Each candidate is a full
`check-printability` run on that axis with the profile's limits, and reports: overhang area
needing support (mm^2), the longest bridge span over the profile limit, the unsupported-layer
area, the plate contact area (downward faces within `baseplate_eps` of the lowest point), the
build height and, with `--bed`, whether it fits. Ranking: candidates that fit the bed and PASS
first, then fitting candidates without a FAIL that are not a verified pass, then the rest; within
a group by support area, longest bridge over the limit, unsupported-layer area, build height
(shorter first) and plate contact (larger first); exact ties keep the candidate order. The first
line is `BEST --build-axis=X,Y,Z (...)`, ready to pass to `check-printability`, which gives the
same verdict for it; a table of the top `--top` rows follows, then the full printability report
for the best axis. Exit 0 only when the best candidate is a PASS; 3 when every candidate FAILs
or does not fit the bed (the least bad one is shown with its reasons); 2 when the mesh could not
be read or the best candidate is degraded, inconclusive or not checked; 4 on usage errors.
`--result-json` carries the best axis's printability records, one ADVISORY
`orient-print candidate X,Y,Z` record per candidate with its measured values, and
`data.orient_print` with every candidate's measures. Measured on the 40 x 40 x 12 mm
`bearing_seat_housing.stl` fixture: about 7 s for 26 candidates on 12 cores (release build).

The native Rust CLI includes the mesh and boolean operations needed by this
check; no separate package installation or runtime environment is required.
Both STL inputs must be watertight
and already expressed in the shared assembly coordinate system (i.e. exported from
`assembly.scad` with each part positioned via `at()`, not from an unpositioned part
file) or the check is meaningless.

Then render a preview and actually look at it, same as always:
```bash
openscad --backend=Manifold --render -o build/preview.png --imgsize=1200,900 --autocenter --viewall assembly.scad
```

Fix any failure at the source (wrong parameter, wrong layout position) — do not
loosen an `assert()` or a collision threshold to make a failure go away.

**After any geometry fix, re-run the whole cycle, not just the check you were
fixing.** A fix for one failure can silently break something else that was
previously fine and that nothing was watching — that's exactly how the
connectivity bug above happened: a leg radius was widened until
`scad-check check-collisions` said OK, and the session stopped there instead of
re-running `validate_scad.sh --all`, which would have caught the new
disconnection immediately. Stopping at the first green result for the thing
you were looking at is not the same as the part being right.

## Exit codes — read this before writing a fixture

Checker commands share one target contract: `0` PASS, `3` FAIL, `4` usage error,
`5` inconclusive (measurements exist but do not support a decision), `2` not
checked (input or a required tool is absent and nothing was measured), `1` crash.
**Exit 2 and 5 are never a pass.**

The codes are fixed per command and listed by `scad-check list --exit-map`
(`degraded` is the code for "could not measure"). Known exceptions in 1.0:

| Command | Differs from the target |
|---|---|
| `validate` (and `validate_scad.sh`) | FAIL = 1, degraded = 2, usage = 5 (kept for callers of the former script); a missing project directory or a refused build path (symlinked `build/` or a symlink below it, `..` in `BUILD_DIR`, a build path outside the project) = 4 |
| `receipt-sign`, `incidents` | FAIL = 1 |
| `env-gate` | FAIL = 5, usage = 2 |
| `check-plan`, `check-proportions`, `check-param-context` | unreadable input = 1 |
| `bore-candidates` | FAIL = 4, usage = 2 |
| `check-collisions`, `motion-sweep`, `check-printability`, `check-fasteners`, `check-intake`, `check-subfeature-overlap`, `acceptance`, `check-metal-strength`, `emit-part`, STEP commands | degraded = 2, not 5 |

`check-collisions` also uses exit `5` when its measured interval crosses a limit;
its legacy degraded result remains exit `2`.

A missing solver follows the "not checked" rule: `check-fea` without Gmsh
returns `2` if nothing was measured, `5` if an earlier refinement level was.

For non-benchmark strength cases, `fea.json` may declare `model_form_factor` (a finite number at least `1.0`). A
PASS requires this allowance to be declared: without it, the computed finest-level safety factor is recorded but the
strength verdict is INCONCLUSIVE. With it, the empirical interval is
`[SF * (1 - GCI_fine) / model_form_factor, SF * (1 + GCI_fine)]`, where GCI is expressed as a fraction. If the fine
GCI is unavailable, the checker uses zero and states that assumption in the record. The record's measured safety
factor is computed from yield strength divided by finest-level peak von Mises stress; a declared factor alone is not
evidence. Benchmark cases compare response against a declared reference and omit `uncertainty_kind` because they do
not make a strength claim.

## STEP export

`scad-check export-step --step input.step --output output.step` round-trips an OCCT B-rep and records its computed volume and centroid; it requires the `occt` feature and emits no faceted-approximation or deviation property. Mesh input remains faceted and must use `--stl` with an explicit `--deviation-mm`.

### Collision Validation Records

`check-collisions` and `validate` emit one Validation Record v2 entry for each
part pair whose bounds bring it within the checker's query reach. Each entry
has a stable pair `id`, `check: "collisions"`, `checker_version`, a verdict,
and `evidence_class`. `derived_from.geometry` lists both input STL paths and
their SHA-256 digests; a missing digest forces a non-failing result to
`INCONCLUSIVE`. A computed signed clearance (negative for penetration) or
declared interference depth appears in `measured` with its unit, limit, sense,
and uncertainty interval. `resolve.limit_source` identifies the `joints.json`
contact range or `--min-clearance` option that supplied the limit.

Each measured interval states its basis and whether it is a `proven bound` or an
`empirical estimate`. Collision contact and distance queries operate directly on
the input triangle meshes, so records use a zero-width `proven bound` interval
and `BOUNDED` evidence for the mesh measurement. STL facet error relative to a
design surface does not widen a mesh-to-mesh result. There is no sampled or
voxel approximation in this check, so collision records do not use empirical
intervals and no straddling-interval test path applies. Missing hashes still
make a PASS record INCONCLUSIVE while preserving FAIL verdicts. The `exit 5`
code remains available for an inconclusive measured interval if an approximate
measurement path is introduced later; the current exact mesh-query path does
not produce one.

**Do not renumber a command silently** — scripts branch on these values. When
writing a fixture, derive the expected code from `scad-check list --exit-map`
or by running the checker once, not from memory.

---

## Assembly behaviour (`scad-check check-behavior`, P23, added 2026-11-18)

Behavior checks attach Validation Record v2 entries for each judged gate (`holds`, `moves`,
`stands`, and `kinematics`). Each record carries the checker package version, `SAMPLED` evidence
class, the measured finding count and interval, `at_most` sense, the behavior declaration path and
SHA-256 as its requirement source, the `scad-mesh behavior pose sampling` solver, and each STL
rendered and loaded for the behavior measurement, preserved under `build/behavior/evidence/` with
its SHA-256 digest. This also covers direct `check-behavior` runs without pre-positioned STL files.
`record::push` serializes records into the check's
`{"records":[...]}` outcome. A missing geometry digest makes a PASS record INCONCLUSIVE while a
FAIL remains FAIL. `resolve.limit_source` names the `behavior.json` file that supplied the gate
declarations; a PASS with no readable requirement source is INCONCLUSIVE.

Each record uses the gate name as its ID and `behavior` as its check. `measured.value` is the
computed number of distinct failing findings for that gate (zero for PASS), `unit` is `failing
sampled findings`, and `limit` is zero with `sense: at_most` (the gate accepts zero failing
findings). This computed finding count is not a physical clearance or angle. `uncertainty` contains the observed count interval across the finite pose set and is
marked `empirical`, with its basis stating the sampled pose count. This describes only the sampled
poses and does not claim a proven bound between them. The current `behavior.json` pose grid lists
explicit values rather than a uniform sampling step, so no continuous-motion step bound is
inferred; refine the pose grid to investigate behavior between its declared poses.
`derived_from.geometry` lists every positioned input STL path and SHA-256, while
`derived_from.requirement_source` identifies `behavior.json`. A PASS whose geometry hash is missing
is emitted as INCONCLUSIVE with the missing digest retained as null; a FAIL remains FAIL even when
its digest is missing. Gates skipped because their required declaration is absent do not produce
records.

Every declaration file says what SHOULD touch. INC-2026-11-18-01: a double-wishbone axle passed
every gate while its arms floated, because the rod ends that join arm and upright (purchased)
were never modelled. `behavior.json` (copy `templates/behavior.json`) lists every **body**: one or
more `-D` render sets of `assembly.scad` (parts via `MODE="part"`, vitamins via your own vitamin
mode), `static` for bodies the motion does not move, and `mass_g` or `density` (g/cm³). A body with
neither is judged for every density from 1.0 to 7.85: if only some tip the assembly over, STANDS is INCONCLUSIVE (exit 5). The pose grid (`poses`, every combination passed as `-D`) replaces a project-made
sweep script for linkages `scad-check motion-sweep` cannot express (four-bars, steering plus bump).

| Gate | FAIL when |
|---|---|
| HOLDS | a body is in no joint; a joint gap exceeds its `max_gap` at any pose; `max_gap` > 1.0 mm (fixed cap: model the bridging part); the joint graph splits, or a group does not reach a `ground` body |
| MOVES | two non-joint bodies intersect > 0.01 mm³ at any pose; a `clearance.pairs` entry (or `default`) is undercut |
| STANDS (only with `ground`) | a ground body's lowest point is off `ground.z` by more than `tol`; the mass centre's XY leaves the convex hull of the ground-contact points (prints the margin) |

Joint pairs may overlap (a ball in its cup, a screw in its insert). Renders are cached in
`build/behavior/`, keyed on every `.scad` file's content. Exit 0 / 3 / 4 (usage: bad JSON, unknown
body). Not physics: no forces, friction or strength.

### Kinematics (P24, 2026-11-18)

HOLDS only says a joint gap is small. A body held by one ball joint "holds" and still spins
(INC-2026-11-18-07 research). Give each joint `type` (`fixed` 6 constraint rows, `ball` 3,
`revolute` / `slider` 5, needs `axis`) and `at` (assembly coords), and declare
`"dof": {"count": N, "why": [...], "idle": [{"body", "why"}], "at": {<pose var>: value}}`.
At the `dof.at` pose (default: first) the check builds the constraint Jacobian and prints
`DOF: computed N, declared M + k idle`. More = FAIL naming each body that can still move with the
others held; fewer = FAIL "mechanism locked". `at` must lie within `max_gap` of one body and 5 mm
of the other (a ball centre sits inside the ball). A typed joint on a multi-piece body is FAIL
(split it). `angle` {`echo`: VAR, `max_deg`, `source`} reads `ECHO: VAR = v` from an OpenSCAD run
at every pose; |v| over the limit = FAIL with the pose; no `source` or VAR not printed = exit 4.
No `type` anywhere = `KINEMATICS SKIP` (old files keep passing).

## Static strength (`scad-check check-strength`, gate `strength`, P24, added 2026-11-18)

INC-2026-11-18-07: 16 insert holes were cut at the knurl OD and too shallow; every gate passed.
**Inserts:** a `fasteners.json` entry with `"insert": "M3"` (sizes in `references/inserts.json`,
CNC Kitchen datasheet), `"insert_in": "<part>"`, `"insert_from"`: distance along the axis to the
insert's top face. Measured on `build/positioned`: hole Ø within [D3 − 0.05, D3 + 0.35], blind depth
≥ L + 1 (or through), material all round at D3/2 + W.
**Loads:** `loads.json` (copy `templates/loads.json`). The part is sectioned every 1 mm between
`support` and `at`; σ = |M|·c/I + |F·n|/A against `references/materials.json` (mean − 1σ of the
TDS), Z strength when the stress runs within 30° of `print_up`; safety default 2. A station with
no section = load path broken. Exit 0 / 2 (nothing declared: SKIP) / 3 / 4. `validate_scad.sh`
turns exit 2 into FAIL when a part mentions inserts and `fasteners.json` declares none (R-25).
Spring cases need `max_shear_mpa` and snap cases need `max_strain` to judge their computed stress or strain.
Without that limit, the case is NOT CHECKED (exit 2), even if another declared limit in that case holds.
Any failed limit in this or another case still returns FAIL (exit 3).

---

## Tolerance stack-up (`scad-check check-stackup`, gate `stackup`, P45, added 2026-11-29)

`stackup.json` declares one-dimensional chains. Each link has `nominal_mm`, `sign` (`1` or `-1`), and exactly one of
`tol_mm` (symmetric half-band), `dev_mm` (lower and upper deviations), or `iso` (verified ISO 286 class). A chain may
set `min_gap_mm` (default 0), `max_gap_mm`, and `method` (`worst`, the default, `rss`, or `monte_carlo`). The nominal gap sums
signed link midpoints. Worst-case bands sum; RSS combines their squares. `worst` fails if any possible gap leaves the
allowed interval. `rss` fails when the statistical interval leaves it and warns when only the worst-case interval does.
Monte Carlo requires a reproducible integer `seed`, optional `samples` (100000 by default; 1000..10000000), and
`max_scrap_rate` in (0,1). Monte Carlo can PASS only when its worst-case interval also fits; if its sampled
scrap result passes but the worst-case interval leaves the limits, it is INCONCLUSIVE with the same warning as RSS.
An empirical chain whose links all read hashed `samples_file` data treats those samples as measured input and keeps
the sampled result. Each link must declare `dist`: normal with `mean_offset_mm`, positive `sd_mm`, and
`source`; uniform over its own tolerance band; or empirical with a project-relative `samples_file`, at least 30
deviations in mm, and `source`. An optional chain `correlated` list pairs two normal link names and a `rho` in (-1,1).
The checker reports the scrap fraction with a 95% Wilson interval, gap percentiles, and three largest squared
link-gap correlations. An upper Wilson bound above `max_scrap_rate` fails; Monte Carlo records are estimates, not proofs.

ISO classes use the verified `scad-check check-fits` table; for example H7/g6 at 20 mm yields a 0.007–0.041 mm clearance band.
The tool reads declared link dimensions. Use tolerances measured from printer coupons for printed parts. No `stackup.json` (or no chains) is SKIP. The `stackup_chain` fixture covers pass, fail,
RSS, asymmetric and ISO bands, invalid declarations, missing files, and the `validate_scad.sh --all` gate.

## Protected limits (`scad-check check-limits`, gate `limits`, P25, added 2026-11-18)

The gates read their limits from files the agent writes, so one edited number turns a FAIL into a
PASS. `scad-check check-limits check` lists every limit and which way is looser:
- `behavior.json`: `max_gap`, `angle.max_deg`, `ground.tol` (bigger = looser); `clearance` (smaller);
- `loads.json`: `safety`, `|force_N|` (smaller = looser);
- `joints.json`: interference range (wider), `min_clearance_mm` (smaller), and `contacts[].coaxial.angle_tol_deg` / `offset_tol_mm` (bigger);
- `attachments.json`: `min_material_mm` (smaller);
- part files: `EXPECTED_BBOX_TOL` (bigger), and `NO_*` / `MARGIN_EXCLUDES_OK` / `PREVIEW_FILE` (presence).

Show the list to the user. After their yes, run `scad-check check-limits approve --quote "<their words>"`;
the stop hook blocks a lock (however it was written) whose quote is not one whole message, or one whole line of one, that the user typed (at least 8 characters; injected context does not count). After that, a loosened or removed limit or a
new opt-out is `limits=FAIL`, and a tightened one passes with a NOTE. A limit whose source or `why`
says estimate / ◇ / PATIKRINTI prints `OPEN QUESTION`: ask or measure, then re-approve.

**Receipt.** `validate_scad.sh --all` writes `build/.validation_state.json` with the sha256 of every
`.scad` source, every root `*.json` declaration (`declarations`) and the skill version (`skill`). The
stop hook blocks the session end when a touched project's declaration changed after that run. Only an
`--all` receipt defines a project (a single-file run in a scratch dir does not); an `--all` receipt
from before P25 has no `declarations`, so the hook then flags only the root `*.json` the session wrote.

**Tests of the tests (P25).** `tests/mutants.tsv`: each checker's fixture must fail when the checker
is silenced (exit 0) and when it rejects everything (exit 1, positive witness, column 3).
`tests/semantic_mutants.tsv`: plausible logic errors (wall check dropped, depth L instead of L + 1,
no Z strength, angle / DOF slack, head room ignored, limit direction lost) must each be KILLED by an
assertion; CRASH, BASELINE_RED, NOT_APPLICABLE and SURVIVED do not count
(the native Rust implementation). `metamorphic_checks`: moving and turning a whole assembly
(meshes and declared coordinates) must not change any verdict or measurement; it found the hole
diameter flipping 4.60 / 4.65 with orientation (INC-2026-11-18-10).

---

## Project tests, coverage and the release gate (`scad_tests.json`, NEXT.md [F], added 2026-12-05)

A project test file (default `scad_tests.json`, schema `schema/tests.schema.json`) lists requirements;
each points at a check that `validate --all` already runs. Nothing new is computed and the file holds
no limits: thresholds stay in `joints.json` / `loads.json` under `limits.lock`, and any extra key
(`min_clearance_mm`, `limits`, ...) is a schema error, exit 4.

```json
{"schema": 1,
 "requirements": [{"id": "REQ-001", "require": "lid clears board", "applies": "assembled, 20 C",
   "select": {"check": "fits", "parts": ["board", "lid"]}, "min_evidence": "MEASURED"}],
 "profiles": {"print": {"requirements": "all", "min_evidence": "BOUNDED"}}}
```

- `select.check` is a CHECK_RESULT name of validate. `select.parts` [a, b] resolves both names by the
  shared rule (missing or case-only ambiguous → exit 4) and picks the one declared contact between them
  (none or two → exit 4); `select.id` names a joint or scenario exactly (`loads.json cases[c1]`). With
  neither, every record of the check counts. `require`, `applies` and `exception` are untrusted text:
  never printed, never change a verdict.
- A coaxial requirement uses `select.check: "relations"` and the contact ID in `select.id` (for
  example `joints.json contacts[bore|pin]`). The joint carries `coaxial: {"axis": [x,y,z],
  "angle_tol_deg": ..., "offset_tol_mm": ...}`. Both tolerances and the nominal axis are locked by
  `check-limits`. The validator measures the two parts' cylindrical axes: within both limits is
  PASS; either exceeded limit is FAIL with measured angle and offset; a missing axis, tolerance or
  measurable cylindrical axis is NOT CHECKED and requirement coverage reports UNVERIFIED.
- A motion-range requirement uses `select.check: "motion-sweep"` and the exact `id` from a
  `joints.json` `motion` entry. `scad_tests.json` carries no angle limits: `range_deg` remains the
  protected requirement in `joints.json` under `limits.lock`. The signed sweep record includes its
  measured `swept_deg`; requirement coverage passes only when that interval covers the declared range
  and the sweep record passes without collision. A short sweep or collision fails with the motion ID
  and reached versus required range. A missing motion, range, or measured interval stays UNVERIFIED.
- A parameter-effect requirement selects `check: "sensitivity"` and
  `effect: {"quantity":"x","direction":"increase","parameter":"width","part":"body"}`. The
  named part and parameter must resolve to exactly one MEASURED PASS record; the delta and uncertainty
  are read from that same record (quantities: `x`, `y`, `z`, `volume`,
  `area`, `diagonal`; direction: `increase` or `decrease`). Each successful x1.5 re-render records
  `resolve.measured.quantities.<quantity>.before`, `.after`, `.change`, and `.uncertainty` with
  evidence class MEASURED. Uncertainty is the existing mesh comparison tolerance (`1e-6 *
  max(abs(before), 1)`). It passes only when the signed change exceeds that uncertainty in the
  requested direction; an opposite measured direction fails. Missing measurement data stays
  UNVERIFIED, unless the sensitivity record is INCONCLUSIVE. The declared `check-fits` gain is not
  measurement evidence and cannot satisfy this requirement.
- `scad-check coverage [file]` reads the records in the **signed** `--all` receipt (`records`). A receipt
  that is unsigned, edited, from a single-part run or another checker version, or older than any
  project SCAD/include/import/surface/library source (including a single `.scad` file resolved directly
  from an OpenSCAD library root), JSON or Markdown declaration, empirical stackup `samples_file`,
  `limits.lock`, `libs.lock`, or rendered STL is `COVERAGE_MATRIX: NOT CHECKED`, exit 2. A receipt created with
  user-supplied `--define` values is also rejected. Validation keeps a status record for every
  `CHECK_RESULT` line even when a check emitted its own records, so the row takes the worse verdict.
  Subcheck records (for example `volume_formula`) count under their parent check. Per requirement:
  any FAIL record → FAIL; else any INCONCLUSIVE → INCONCLUSIVE; else no PASS record (none, or only
  NOT_APPLICABLE / ADVISORY) → UNVERIFIED. Exit: FAIL 3, else INCONCLUSIVE 5, else UNVERIFIED 2, else 0
  with `STATUS: PROPOSED_COMPLETE`. Check-wide per-part requirements need PASS evidence for every applicable
  part; `NO_BBOX` opts a part out of dimensions, and parts without `EXPECTED_HOLE` are not feature subjects.
  Feature record IDs such as `features peg.stl …` are attributed to `peg`. `select.part` and a sensitivity
  effect's `part` scope the row to that part, and the report shows `k of n subjects`. ADVISORY is not PASS.
  `topology`, `proportions`, `silhouette`, `bore_reachability`, and `printability` have no per-part records;
  their check-line status is the subject for the whole check, so they do not claim per-part coverage. Fasteners
  records are per fastener, not per part, so that check also uses its whole-check status. The current printability
  status is ADVISORY and cannot satisfy a PASS requirement.
  A measured PASS whose uncertainty interval crosses its limit is treated as INCONCLUSIVE. Evidence is
  the weakest class of the PASS and ADVISORY records.
- `scad-check test [file]` runs `validate --all` and then `coverage`; a validate that cannot run is NOT CHECKED.
- `scad-check approval status|approve [file] --profile <name> --quote "<the user's words>"` (P76) writes `requirements.lock`;
  select the same named profile used by `release-gate` (or set `SCAD_REQUIREMENTS_PROFILE=<name>`):
  the test file's sha256, geometry sha256, source/declaration digest, profile name and checker version.
  Existing locks without the source/declaration digest and profile binding are VOID and must be renewed.
  Approval requires a quote of at least eight characters and refuses coverage containing FAIL.
  `status` prints the quote and approval date with `SPEC_CHECKSUM`, `GEOMETRY`, `INPUTS`, `CHECKER` and `HUMAN_APPROVAL`; a
  changed or unverifiable item makes the approval `VOID`, and a matching checksum without a quote is
  `WAITING`. Only `APPROVED` exits 0. The stop hook checks this lock's quote like `acceptance.lock`.
- `scad-check release-gate [file] --profile <name>` is **fail-closed**, first failing step wins:
  unknown profile 4; no current signed receipt 2; FAIL 3 / INCONCLUSIVE 5 / UNVERIFIED 2; evidence
  below the profile's or the requirement's `min_evidence` 2; failed or inconclusive `limits`, `env`,
  `declarations` or `receipt` checks; approval not `APPROVED` for the same profile 2. Only then
  `RELEASE_STATUS: COMPLETE profile=… spec=… geometry=…`, exit 0. Evidence classes are ranked
  PROVEN > BOUNDED > MEASURED > SIMULATED > SAMPLED > ESTIMATED > HEURISTIC > UNKNOWN; SIMULATED, SAMPLED
  and MEASURED are not truly comparable, so a minimum is a rank, not a kind. Most checks still emit
  UNKNOWN records, so a MEASURED+ profile blocks them: that is the intended result.
- `check-fasteners` records (P66): one SAMPLED record per fastener (`fasteners <name>`), per mount
  (`fasteners mount <part> -> <on>`) and per crossing pair (`fasteners crossing <n>`), verdict = the
  checker's own result. Geometry = every positioned STL the sample points were tested against (sha256),
  requirement source = `fasteners.json` (sha256). No scalar or interval is claimed: the rules test
  12-point rings every 0.5 mm along each axis. A PASS whose inputs cannot be hashed is INCONCLUSIVE
  (exit 5); a FAIL stays FAIL.
  Tool access needs an explicit or inferred `drive_type`; if none is available, the overall check is NOT CHECKED
  (exit 2) unless another fastener, mount or crossing fails. Supported values are `hex_key`, `screwdriver` and `wrench`.
  Parts that go on after the screw is driven are listed in its `installed_before` (e.g. `["leg"]`): tool access is not
  checked against them, and the report says so. Head room is still checked against every part.

**Two gates, opposite failure modes.** The stop hook (`hook stop-gate`) is **fail-open**: it is a
reminder for the agent, exits 0 on its own errors and can be disabled (`SCAD_STOP_GATE=0`). The release
gate is **fail-closed**: anything not shown to pass blocks. An agent reports at most
`PROPOSED_COMPLETE`; `COMPLETE` comes only from `release-gate`.

**What a receipt proves.** The receipt HMAC key is a file the agent can read with the same OS rights as
the checker, so an agent can re-sign an edited receipt. HMAC receipts catch accidents and stale runs,
not a dishonest agent; they are not independent proof. Independent proof needs the validator to run
sandboxed under rights the agent does not have (planned for v1.2).

Deferred: exceptions that waive a FAIL, per-feature selection, and per-row relations/motion records.

---

## Attachment points (`scad-check check-attachment`, added 2026-09-11)

Every other check in this chain asks whether a part is **correct** — one solid,
the right size, free of collisions, bores that reach. None of them asks the
previous question: **does this part have anything on it to attach with at all?**

Confirmed failure, not hypothetical: a side panel shipped as a bare
3 × 229.7 × 200 mm rectangle with zero attachment features. It passed
connectivity (one solid), dimensions (exactly the declared size) and collision
(a separate finding) while being physically impossible to fasten to anything.
The author had removed the bosses earlier "to make the assembly fit" and never
restored them, and nothing noticed — because connectivity checks whether a part
is one body, never whether that body carries attachment features
(`INCIDENTS.json` 2026-09-11, "side panels: (a) no fastening at all, (b) collided
with the posts"; server_rack_modular_v4 v8).

Declare each fastener's point in a project-root `attachments.json`:

```json
[
  {"name": "side_panel_to_post_front",
   "part": "side_panel",
   "at": [4.5, 20, 15],
   "feature": "m3_boss",
   "min_material_mm": 6.0}
]
```

`at` is in the part's **own local coordinates** (the system the part file is
modelled in and its STL exported from) — this checks the part, not the
assembly. `part` is matched case-insensitively as a substring against each
input STL's basename, the same convention `scad-check check-collisions` and
`scad-check check-bore-reachability` use.

`min_material_mm` is optional. With it, a ring of points at half that radius
around `at` is also sampled, which separates a real boss from a sliver that
happens to cross one point. Fewer than half the ring solid reports "likely a
sliver" — advisory wording, because it is not certain.

`validate_scad.sh --all` picks the check up automatically once the file exists,
the same convention `bores.json` uses. A declared point with no material fails
closed: a fastener cannot go through air. Getting the point wrong (declaring it
in assembly coordinates, say) produces a failure, not a false pass — the safe
direction.

This check is implemented by the Rust CLI and needs no separate runtime setup.
Regression fixtures: `tests/fixtures/attachment_missing_fail` (real incident
shape) and `attachment_present_pass` — a true A/B pair on the same declared
point.

## Log verbosity

`validate_scad.sh` drops OpenSCAD's cache and mesh statistics (`Geometries in cache`, `Genus:`, ...) from its log; no check reads them. `SCAD_VERBOSE=1 bash scripts/validate_scad.sh ...` prints the full OpenSCAD output.

## Migrating an older project

Projects written before 2026-11-01 have no `EXPECTED_BBOX` / `EXPECTED_THROUGH_HOLES`, so
`declarations=FAIL` on the first run. There is deliberately no script that writes them from
the current STL: that would declare whatever the part is now, including its bugs, and the
size and hole checks would then prove nothing. Per part:

1. Take the intended numbers from the source of truth (plan, `params.scad`, drawing, the
   user's spec) — not from the render.
2. Write `// EXPECTED_BBOX: [x, y, z]` and `// EXPECTED_THROUGH_HOLES: N` from them.
3. Run `bash scripts/validate_scad.sh parts/<part>.scad`. A `dimensions` or `topology` FAIL
   now is a real disagreement between intent and geometry: fix one of them, never the
   declaration alone to match the mesh.
4. A part where a number does not apply (organic shape, shared library file) gets
   `// NO_BBOX: <why>` or `// NO_THROUGH_HOLES_CHECK: <why>` instead.

`scad-check stl-extent build/<part>.stl` shows the measured extent for step 3's
comparison.

## Geometry, not declaration (P26, 2026-11-19, Fable audit)

An independent audit found that "joined" and "retained" were proven by a declaration plus a point
inside the part's own mesh: a shelf 110 mm above its base passed every gate (rc 0). Since P26:

- `contact_geometry` measures every declared joint on the positioned meshes (cap 1 mm); names match
  exactly (a label "s" used to match every part, in collisions and motion sweep too).
- `behavior.json` is required for an assembly of 2+ printed parts and must list every printed part.
- A part that renders nothing FAILs unless it declares `// LIBRARY_FILE: <reason>`; a lone file runs
  connectivity; an unreadable declaration (`EXPECTED_BBOX: [L, W, H]`) FAILs instead of "skipping".
- Fasteners must seat the head on material and pass through a part; strength cuts one section piece
  (the one on the support-load line) from 0.2 mm inside each end. An interface screw whose head clamps
  a part from another module sets `"seat_external": "<reason>"`: that waives the head seat only, the
  shank must still pass through material. A screw that clamps a purchased body (a servo tab) lists that
  body in `fasteners.json` `"purchased": {"servo": {"MODE": "vit", "VIT": "servo"}}`: the check renders
  it from assembly.scad with those `-D` values into `build/purchased/` (never `build/positioned/`, so
  collisions do not see it) and treats it as material, `into` included (P26c).
- P27 (Fable calculation audit, 2026-11-19), what the numbers now mean:
  - strength: bending is unsymmetric (full second-moment tensor), so an oblique load adds both
    components; an insert's blind depth is bisected to 0.01 mm, not rounded up.
  - motion: `range_deg` [0, -90] is swept as [-90, 0]; `step_deg` <= 0 is bad input; a declared contact
    keeps the motion's `min_clearance_mm` unless it states its own (P27b); `teeth` is honoured only if
    every vertex of the part maps onto it after one pitch.
  - fasteners: `instances` add to build/positioned; a screw without `start` and an open mesh (an edge with
    an odd number of faces; 4-face edges from touching solids are fine) are bad input; thread material
    must start at the tap drill (d - P)/2 + 0.04 d, P from ISO coarse or the fastener's `pitch`; a covered
    host hole is found by clustering the uncovered contact face (density by area); renders re-make when an
    imported file changes.
  - limits.lock (schema 2): implicit defaults (clearance default, ground tol, interference [0, 0]), motion
    step and range, each motion's whole driver set, every contact (a new one is a new opt-out) and the
    force direction are locked; a new clearance pair, contact range or contact clearance is compared with
    the default it overrides. An older lock prints an OPEN QUESTION until the user re-approves.
  - behavior: imported files are part of the render cache key; an angle echo printed twice (mirrored copy)
    is judged by its worst value.
  - features: a hole is a contour enclosed by an odd number of others (a solid pin is not a hole).
  - dimensions: the tessellation bound excuses only a shorter extent; a longer one gets the 0.005 mm floor,
    or the circumscribed overshoot when the file uses `offset(delta=)` (its mitred corners stick out).
- Every `LAYOUT` row gets its own positioned STL, including instances that reuse a part file (mirror
  copies such as `upper_arm_l`); before, the whole left side of an axle never reached collisions,
  contact_geometry, fasteners or the motion sweep. Name those copies in `joints.json` contacts,
  `static` or a driver group like any other part. Every part name in every declaration is exact
  (motion sweep, strength `insert_in`/`part`, fasteners `into`/`mounts`, bores): `upright` never means `upright_l`.
- The receipt keeps its `--all` record across single-part runs; a receipt written by hand blocks the
  session; locks are checked by file (however written) against whole user messages.
- `limits.lock` also pins `EXPECTED_BODIES`, `LIBRARY_FILE`, bare `PREVIEW_FILE`, loads `reach` and
  (any change) `material`, `print_up`, `support`, `at`, `part`, and `motion[].min_clearance_mm`;
  deleting the lock after it existed FAILs. The marker regexes live in `native Rust marker handling`.

## `check-gcode`

`scad-check check-gcode --gcode <file.gcode> [--profile <id> | --profile-file <path>] [--stl <part.stl>]`
reads slicer feature comments and extrusion moves without requiring a slicer installation. It reports support
filament, support layers, bridge runs and first-layer information against the selected manufacturing profile.
Exit 2 means feature comments are absent and the file could not be checked; exit 3 means a checked limit failed.
# Independent comparisons (`scad-check compare`)

`scad-check compare --result result.json --reference reference.csv|run.dat --spec compare.json [--ccx-units N-mm-s] [--result-json out.json]`
compares each named `MEASURED` Validation Record with one reference row. A spec is a JSON array with
`record_id`, `reference_key`, `unit`, `tol_abs`, `tol_rel`, and `mode` (`code_to_code` or `measured`),
plus optional `u_num`, `u_input`, `u_ref`, `k` (default 2), and `reduction`. CSV columns are
`key,value,unit[,u]`. Only mm/m, MPa/Pa, and K/degC are converted. A record/spec unit mismatch is a usage error; an incompatible reference unit makes that comparison INCONCLUSIVE.

The signed error is `E = S - D`; the comparison band is `tau = tol_abs + tol_rel * |D|`. With all
three uncertainty inputs known, `U = k * sqrt(u_num^2 + u_input^2 + u_ref^2)`: PASS requires
`|E| + U <= tau`, FAIL requires `|E| - U > tau`, and the overlap is INCONCLUSIVE. If any
uncertainty is absent, the check compares `|E|` with `tau`, labels the evidence ESTIMATED, and names
the missing uncertainties. `mode=code_to_code` is verification, not validation; `mode=measured`
compares against a measured reference.

CalculiX `.dat` references (tested on real `ccx 2.23` output, fixture
`scad-checks/tests/fixtures/calculix_cube_real.{inp,dat}`) need `--ccx-units N-mm-s`: the file states
no units, and N-mm-s (stress MPa, length mm, force N, frequency Hz) is the only supported system.
Raw keys identify one quantity, set, time, entity and component, for example `S:EALL:1:7:2:xz`
(time printed as `0.1000000E+01` becomes `1`; the `.dat` stress order is xx, yy, zz, xy, xz, yz,
not the `.frd` order). Derived keys carry their reduction tag and only match an entry with the same
`reduction`: `S:<set>:<time>:ip_vm_max` (von Mises per integration point, then max),
`U:<set>:<time>:nodal_u_norm_max`, `RF_TOTAL:<set>:<time>:<x|y|z>` (`nodal_rf_vector_sum`) and
`FREQ:MODE:<n>` (`modal_frequency_hz_by_mode`). Multiple time blocks are never merged. Overflow,
truncated rows, duplicate keys and negative eigenvalues are rejected.

Missing records or reference keys are INCONCLUSIVE (exit 2); any FAIL takes precedence (exit 3),
usage errors exit 4, and other inconclusive comparisons exit 5. Comparisons append `compare:<id>`
records and preserve source records. A missing geometry hash can prevent a PASS record from being
traceable; such a result is emitted as INCONCLUSIVE.

# Service access (declared tool paths)

`scad-check check-service-access --project-dir PROJECT` reads `maintenance.json` beside the plan
and positioned part meshes from `build/positioned`. A tool mesh is in its engagement pose in the
assembly world frame; `approach.direction` translates it along a straight path for
`approach.length_mm`. Optional hand meshes are checked as additional moving bodies, and an
optional `actuation.mesh` is checked at the target pose. Mark
`actuation.over_approximation: true` when that envelope is conservative; a collision then remains
INCONCLUSIVE. `withdrawal.reverse_approach: true` checks the reverse translation. Use
`--positioned` or `--maintenance` to select other inputs.

`allowed_contact.mesh` is a closed tool-tip region mesh in the same engagement pose as `tool.mesh`;
the checker subtracts that region from the tool, so a handle overlap cannot be hidden by the tip
exception. Along the whole path the full tool is swept against every other part, the tip-less
handle against the target, and each hand envelope against all parts. Make the tip region cover
every part of the tool that may legitimately come closer than `min_clearance_mm` to the target.
A failed solid difference leaves the path inconclusive. The actuation envelope is tested against
the target too, so it must not include the tip contact region.

The minimum clearance declaration is in mm. `--step-mm` sets the smallest unresolved subdivision
interval (default 0.4 mm); `--eps-mm` is a geometric uncertainty allowance (default 0.1 mm).
Each accepted interval uses the translation bound `min(d_i, d_i+1) - step/2 - eps`; a PASS
record's measured value is the smallest such proven bound (BOUNDED), never below the limit. An item
passes when at least one path is certified clear. Definite mesh intersections fail a path; paths
that exhaust the time budget or retain an unresolved clearance interval are inconclusive.
No automatic path planning or ergonomic/regulatory compliance is implied.

MIL-STD-1472F Figure 39 and DOD-HDBK-791 Figure 4-14 contain historical access-opening references
that may inform project-specific requirements. Treat their dimensions as optional references and
enter a project-specific `min_clearance_mm`; this checker has no standards-based default. The
research notes identify those figures but do not include their numeric dimensions, so values are
not reproduced here.

# Wear (PV and Archard)

`scad-check check-wear` evaluates only the cited conditions in `materials/wear.toml` against a project's
`wear.json`. A PV limit is a thermal operating limit; it does not predict wear life. The current model does not
include run-in, transient temperature, changing contact geometry, debris, misalignment, or changing lubrication.
For RTP wear-factor rows, K is valid only inside that material and counterface's tested PV window; the checker
never extrapolates beyond it. RTP's stored convention is `per_force` (K in mm³/(N·m)); suppliers may instead report
K per unit pressure, which is not interchangeable. The result is an ESTIMATED Archard depth based on the declared
load, projected area, speed, and life, not a measured part-life guarantee. FDM/printed materials without a matching
cited row, unknown counterfaces, unsupported lubrication, and unsupported temperatures remain INCONCLUSIVE.
A row's test temperature is used when checking ambient compatibility. The igus PV limit is stated at +20 °C;
its verdict is INCONCLUSIVE when ambient differs by more than 10 °C from +20 °C, or falls outside the additional
cited igus operating range of −40 to +130 °C. RTP wear-factor
rows do not state a test temperature, so this repository assumes 23 °C from ASTM D618 laboratory conditions;
this is an assumption, not a temperature reported by RTP. For these rows, an ambient more than 10 °C from
23 °C in either direction is INCONCLUSIVE. Absolute-zero and colder ambient values are accepted when above
−273.15 °C. If any wear item is malformed, the command reports the usage reason on stderr. When another
well-formed item FAILs, FAIL takes precedence over USAGE: the command exits 3 and retains the FAIL record
lines while reporting malformed-item details on stderr.

# Scan ingest

`scad-check scan-info` reads PLY (ASCII or binary, little or big endian), XYZ/TXT text files, and E57 point clouds.
PLY and XYZ have no inherent unit; `--units-mm-per-unit` defaults to `1.0` and scales their coordinates for the
reported millimetre bounding box. E57 coordinates are metres and are converted to millimetres. The E57 reader applies
each scan's pose and converts spherical coordinates to Cartesian when needed. Non-finite coordinate values are
rejected and counted separately from E57 records marked invalid (or containing direction-only coordinates). Scan
ingest does not create verdict records. XYZ normals are returned only when all finite points have a normal. Registration
and deviation mapping are planned for v1.9.

## Normal conformance decision from uncertainty

`scad-check conformance` combines named independent standard uncertainties as
`u_c = sqrt(sum(u_i^2))`. For a normal distribution, two-sided conformance is
`p_c = Phi((T_U-y)/u_c) - Phi((T_L-y)/u_c)`; lower-only and upper-only use
`Phi((y-T_L)/u_c)` and `Phi((T_U-y)/u_c)`. It reports `p_nc = 1-p_c`,
acceptance and rejection limits, and uses explicit `p_acc` and `p_rej` (both
0.95 by default): PASS requires `p_c >= p_acc`, FAIL requires one tail alone (`p_nc_lower >= p_rej` or `p_nc_upper >= p_rej`; never `1-p_c`),
and the overlap is INCONCLUSIVE. `--U NAME=VALUE --k K` accepts expanded
uncertainty components and converts each to standard uncertainty as `U/K`.
The two-sided limits are numerical roots; if the target probability is
unreachable there is no acceptance interval.

The probability equations and the use of standard uncertainty are based on
JCGM 106:2012, expressions (6)–(11), clauses 7.2.6–7.7 and 8.3.2–8.3.3.
The supplied ISO 14253-1:2017 foreword states that the third edition replaces
the old default `w=2u` guard band with a 95% default conformance probability.
Both `p_acc` and `p_rej` remain explicit parameters, each defaulting to 0.95;
the ISO nonconformance limit value and the text of clauses 4–6 were not read or
verified. The exact JCGM 106 probability determines the verdict; no `w=2u`
default is used. The command uses the common exit codes: PASS 0, FAIL 3,
usage error 4, and INCONCLUSIVE (the uncertainty zone) 5. Probability limits
must be strictly between 0.5 and 1.
## Point-to-plane scan registration (v1.9 item 7)

`scad-check scan-register --scan <file> --nominal <stl> [--max-match-mm d] [--overlap-fraction f] [--json]`
aligns an XYZ, PLY or E57 scan (coordinates in mm) to the nominal STL and reports the rigid scan-to-nominal
transform, RMS, overlap, iterations, convergence and the condition number. Exit codes: 0 converged, well conditioned
and at most 5% unmatched (PASS), 5 for an unobservable direction, too many unmatched points, or a PLY, E57 or STL
scan that does not converge (INCONCLUSIVE), and 4 for usage error, unreadable input, or an XYZ scan that does not
converge.

Each iteration projects scan points to the nominal surface with the Parry mesh query (points farther than
`--max-match-mm`, default 2 mm, are unmatched and unused), keeps the closest `overlap_fraction x N` matches (trimmed
ICP, N = all scan points, default 0.8) and solves the point-to-plane least-squares system for a small rotation about
the matched centroid plus a translation (faer thin SVD). Iteration stops when the update moves points by less than
1e-9 mm or the RMS stops changing; 100 iterations without that is an error. Scans above 50 000 points are subsampled
with a fixed stride for the iterations; the final statistics use every point. For STL, a deterministic 5,000-point
sample selects the multi-start pose, then ICP refines it against the full scan. This bounds multi-start cost while
retaining full-scan final statistics. The default start is identity, so the
scan must already be within roughly `--max-match-mm` of the nominal; the library API also accepts an initial
transform or searches identity plus the 24 proper axis-aligned rotations. Starts align the scan centroid to the
nominal's area-weighted surface centroid. The winning start has the most matches, then the lowest trimmed RMS.

At convergence, more than 5% unmatched points makes registration INCONCLUSIVE. This fixed quality gate is stricter
than `--overlap-fraction`: lowering the overlap may let ICP solve through clutter, but cannot turn a scan with more
than 5% unmatched points into PASS. The allowance tolerates a small outlier share while rejecting the audit's
roughly 8% wrong-pose cases.

## Scan deviation coverage and transforms

`scad-check scan-deviation --nominal <stl> --scan <file> --max-match-mm <d> --tolerance-band <d> --out <ply>`
records `rejected_non_finite` and uncovered nominal area. By default, uncovered area above 1% returns INCONCLUSIVE
(exit 5); `--max-uncovered-percent` sets a value from 0 to 100 and is recorded. Coverage is measured after
`--sample-points` sampling. A one-sided scan of a closed part is INCONCLUSIVE when more than the limit remains
uncovered. More than 1% rejected points is also INCONCLUSIVE; the share is rejected / (loaded + rejected), including
E57 `invalid_e57_points` (scan-register uses its declared count when available). A deviation beyond the tolerance
band remains FAIL even when coverage is low.

The optional `--transform` accepts a raw transform or scan-register JSON/result JSON. Rotation must satisfy the
largest element of `|R^T R - I| <= 1e-6` and have positive determinant. Available nominal and scan hashes are checked;
inputs without hashes produce a NOTE. A registration verdict other than PASS cannot support a PASS deviation result.

Observability: the condition number is the largest over the smallest eigenvalue of the 6x6 normal matrix built
about the matched centroid with rotation columns scaled by the RMS radius of the matched points, so it does not
depend on part size or position. Normals for this diagnostic are the STL's facet normals smoothed across edges where
facets meet at less than 30 degrees, sharper edges kept (angle-weighted corner normals), so a tessellated cylinder or sphere is treated as
the smooth surface it approximates. Above 1e4 the registration is INCONCLUSIVE and the record names the weakest
direction as a unit twist about the origin (rotation X/Y/Z in rad, then translation X/Y/Z in mm); the solve does
not move along such directions, so they keep the start pose. Measured on synthetic scans (4000 points, 0.02 mm
noise): box 3.6, 100 x 20 x 3 mm plate 33; capped cylinders (30 to 128 facets) 7.7e7 to 3.8e9, sphere 4e8,
open tube infinite. Consequence: a polygonal prism with facets meeting at less than 30 degrees (13 or more sides)
is treated as a cylinder. The threshold is diagnostic, not a metrology acceptance tolerance.

The Validation Record (`metrology.icp`, MEASURED) stores the trimmed RMS, the nominal STL SHA-256 and the full
result (transform, overlap, matched and unmatched counts, iterations, condition number and limit, degenerate
direction). Synthetic acceptance (unit tests): a box moved 5 degrees about a skew axis and 2 mm with 0.02 mm noise
is recovered within 0.01 degree and 0.005 mm (measured 0.0025 degree, 0.0018 mm with 30 % outliers beyond
`max_match_mm`, all counted unmatched); translation error is measured at the part centroid.
