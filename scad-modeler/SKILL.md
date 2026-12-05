---
disable-model-invocation: true
name: scad-modeler
description: 'Use for complex, multi-part parametric OpenSCAD mechanical assemblies — things with gears, bearings, reductions, multiple interacting printed parts, or where getting a dimension wrong means two parts collide or don''t mesh. Triggers on "gear ratio", "reduction", "bearing", "shaft", "assembly", "BOM", "center distance", "mechanical design", "RC car", "gearbox", "multi-part", "design a mechanism", "which architecture", "gearbox layout", or a brief vague enough that more than one mechanism would satisfy it — or requests to design several parts that must fit together and be validated. For a single simple part, use openscad-cad instead. Adds: gated planning before numbers, calculations before geometry, centralized positions, and dimensional/collision/motion validation. ALWAYS load openscad-cad alongside. ALWAYS query ../INCIDENTS.json (via scad-check incidents) before writing geometry.'
---

# SCAD Modeler — Multi-Part Mechanical Assemblies

For assemblies where parts must fit together (gear meshes, bearing fits, shaft
alignment). A single self-contained part: use `openscad-cad`. Which skill or file
holds a fact: `../references/retrieval.md`.

This file is the rules and commands. The reasons, incident history and longer
examples are in `references/workflow_details.md` under the same section numbers;
open a section there when a rule here is unclear or a gate fails.

## You are not done until these two commands have run

```
scad-check validate --all                    # from the project root
scad-check check-rules --project-dir .
```

Use `scad-check acceptance status --project-dir .` to see the specification
checksum and the human approval status. A changed specification needs the
user's approval for the new contents.

Exit 0 = every executed check passed (the last line counts the not-applicable ones);
1 = a check failed; 2 = `NOT VERIFIED`, a check could not determine its answer, which
is never a pass; 5 = environment.

`CHECK_RESULT env=FAIL` (exit 5) indicates that OpenSCAD, an included library, or
the library version in `libs.lock` needs attention. Report the `ENV_FAIL:` lines.
Once a project validates, pin its libraries with `scad-check env-gate --write-lock`.

Paste BOTH outputs into the final report. A part is finished when the pipeline has
run and you have quoted it, not when you believe it is right (an agent that ran one
checker by hand shipped 3 disconnected bodies; references/workflow_details.md, first section).

## 0. Before anything else

1. Read the project's own facts first (`CLAUDE.md`, `AGENTS.md`, README,
   `design_decisions.md`). Ask once for a missing fact; never guess a bearing bore or
   shaft diameter.
2. Query `../INCIDENTS.json` via `scad-check incidents list` or
   `scad-check incidents search <term>` for entries matching what you
   build. Not after something breaks.
   Then read `references/design_constraints.md` (what earlier designs did not think of:
   head holes, crossing screws, nuts on rails) and answer each line that applies.
3. New designs: write `design_manifest.json` (Stage 0; `scad-check validate --all`
   checks it), classify each component **printed vs purchased**
   (bearings, shafts, fasteners are never printed), and look at 2–3 similar past
   projects. How: `references/intake_and_analysis.md`.

## 0.5. Planning (3+ parts, or an uncertain architecture)

Settle the concept before any formula. Copy `templates/plan.md` to `plan.md`: at
least 2 architecture options (or `<!-- PLAN_EXEMPT: reason -->`), a `Decision` row
with `Status: Confirmed`, and every part that `layout.scad` names. `plan=FAIL` for 3+
parts without it. Method: `references/planning.md`.

## 0.6. Physical assembly narrative (per feature touching a bearing, shaft, fastener, purchased part, or sharing a `union()`)

Before writing that feature's geometry, answer in a few sentences (in
`calculations.md` or the plan): **insertion path** (the whole path from outside to
the seat, not just the seat), **shared-part neighbours** (real envelopes of every
sub-feature in the same `union()`), **retention** (what stops motion in the
directions it must not move), **purchased-part fit** (the install step the real
object needs). For a load-bearing fit with no calibration profile, propose a
`calibration_coupon()` (R-14) yourself.

Every answer becomes a declaration; prose is checked by nothing:

| Answer | Declaration | Checked by |
|---|---|---|
| Insertion path | `bores.json` — `scad-check bore-candidates --scad parts/X.scad` writes it from the CSG tree; delete what is not a bore | `scad-check check-bore-reachability` |
| Shared-part neighbours | `fusions.json`; `// EXPECTED_BODIES: N` | `scad-check check-subfeature-overlap`, `scad-check check-connectivity` |
| Retention | `attachments.json` (`"to": "<part>"`). Every part needs a joint: contact, attachment, or `// NO_JOINT: <reason>`. A contact only says it touches: every part must ALSO be the `"part"` of an attachment, or carry `// NO_RETENTION: <reason>` / `// NO_JOINT: <reason>` (INC-2026-11-07-01) | `scad-check check-attachment`, `scad-check check-joint-graph` |
| Fasteners (every screw) | `fasteners.json` (assembly coords: head seat, axis, length, `into`) | `scad-check check-fasteners` (gate `fasteners`: head room, shank, pilot, bite, crossings) |
| Imported or externally generated parts | export to `build/positioned/<name>.stl`; `fasteners.json` `mounts` (part → host) | `scad-check check-fasteners` (`mounts`: ≥1 screw through it into the host; host heads under it = head blocked) |
| Machine axes (groups) | `joints.json` driver `"parts": [...]` + top-level `"static": [...]` | `scad-check motion-sweep` (unassigned part = FAIL) |
| Purchased-part fit | `joints.json` contact with `expected_interference_mm` and `derivation` | `scad-check check-collisions`, `scad-check motion-sweep` |
| Does it hold / move / stand (parts AND vitamins, over the motion) | `behavior.json`: bodies (EVERY printed part is a body), joints with `max_gap` ≤ 1 mm, pose grid, clearances, ground (required for any assembly of 2+ printed parts, R-24; INC-2026-11-18-01, P26) | `scad-check check-behavior` (gate `behavior`) |
| Is every declared joint real (P26) | contact / attachment names = exact part names | `scad-check check-joint-graph --geometry` (gate `contact_geometry`: positioned meshes within 1 mm, R-27) |
| Is it a mechanism, not a pile (P24) | `behavior.json` joints `type` (`fixed`/`ball`/`revolute`/`slider`) + `at` (+ `axis`), `dof` {count, why, idle}; ball/rod-end tilt `angle` {echo, max_deg, source} | `scad-check check-behavior` (`KINEMATICS`: DOF by Jacobian rank, loose body named, angle per pose) |
| Heat-set inserts, loads (P24) | `fasteners.json` `insert`/`insert_in`/`insert_from`; `loads.json` cases (support, at, force_N, print_up, material) | `scad-check check-strength` (gate `strength`: insert hole Ø/depth/wall, beam stress with Z-layer strength) |
| Tolerance chains (P45) | `stackup.json` additive/subtractive links with `tol_mm`, `dev_mm` or verified `iso`; worst case or RSS | `scad-check check-stackup` (gate `stackup`: gap stays within min/max) |

Templates for all four are in `templates/`. Why this step exists (three "done"
designs nobody could assemble): details §0.6.

## 1. Calculation table (before any geometry)

| Part | Formula | Value | Status |
|------|---------|-------|--------|
| Stage 1 ratio | driven_teeth / driver_teeth | 66/11 = 6.00 | OK |
| Bearing bore | per datasheet | 10mm | PATIKRINTI |

Anything not from a datasheet, spec or prior decision is `PATIKRINTI`; resolve every
one before §2. The table goes into the final report.

## 2. `params.scad` — every dimension, one place

Every dimension used anywhere lives here; a bare number in a part is only for a local
cosmetic detail. `assert()` every relationship the design depends on (ratio near
target, wall still positive after clearance, bore bigger than shaft):

```openscad
gear_module = 1.0;            // NOT `module` -- reserved word
pinion_teeth = 11; spur_teeth = 66;
ratio_1 = spur_teeth / pinion_teeth;
assert(ratio_1 > 5.5 && ratio_1 < 6.5, "Stage 1 ratio drifted from target ~6:1");
```

- A margin assert includes **every clearance term the geometry applies**
  (`_clearance`/`_fit`/`_bias`/`_offset`/`_backlash`), and checks the variable actually
  cut, not a same-family sibling. `scad-check check-margin-provenance` (R-15) flags both; a
  deliberate exception is `// MARGIN_EXCLUDES_OK: <var>`.
- One value used for hardware fit in 2+ places: `use_param("axle_d", "<context>",
  "<constraint>")` in each part plus an `assert()` there (`scad-check check-param-context`,
  R-16). Examples: details §2.

## 3. `layout.scad` — where each part sits

State origin and axes in a comment, then a `LAYOUT` table and `at(name)` module that
translates/rotates a part into place. Copy `templates/layout.scad`.

## 4. Part files — local coordinates

**Before your first part, open `references/examples.md` and `examples/gear_reduction/`**
(102 lines, validates clean); copying beats reconstructing. One file per part, around
its own sensible origin, with origin and print orientation in a top comment; never
transform the whole part inside its file (`at()` does that). For features within a
part prefer BOSL2 attachments (always the `{ }` block form when attaching more than
one). `scad-check env-gate` checks OpenSCAD and the libraries your project includes.

**Every number that came from outside becomes a declaration**, not just code:

```openscad
// EXPECTED_BBOX: [33.595, 33.595, 46]        // required (or // NO_BBOX: <why>)
// EXPECTED_BBOX_TOL: 0.01                    // optional tightening-only tol (mm or [x,y,z])
// EXPECTED_THROUGH_HOLES: 4                   // required (or // NO_THROUGH_HOLES_CHECK: <why>)
// EXPECTED_HOLE: [0, 0, 5.5, "Z", 5.2]       // x, y, z, axis, across-flats Ø, per specified bore
// EXPECTED_BODIES: 2                          // only if genuinely multi-shell
// SENSITIVE_TO: wall                          // re-render with wall x1.5; unchanged = hard-coded
// PREVIEW_FILE: <why>                         // a file showing variants side by side, not one part
// LIBRARY_FILE: <why>                         // a module library under parts/ (renders nothing on purpose)
```

`declarations=FAIL` when the first two are missing or their reason is empty. Never use
`PREVIEW_FILE` to silence a file that renders two real parts.

## 4.5. Purchased hardware — position its body, not just its cavity

Model bearings, motors, screws as positioned NopSCADlib vitamins (`ball_bearing()`,
`screw()`, `NEMA()`) so the checks see them; BOM splits Printed vs Purchased. How:
`references/hardware.md`.

## 5. Gears: BOSL2, never hand-written involute math

```openscad
include <BOSL2/std.scad>
include <BOSL2/gears.scad>
spur_gear(mod=gear_module, teeth=pinion_teeth, thickness=15,
          shaft_diam=motor_shaft_d, pressure_angle=20, backlash=0.15);
```

- Center distance with profile shift: `gear_dist(mod=, teeth1=, teeth2=)`.
- `layout.scad` needs **both BOSL2 includes too**, or positioned gears fail through
  `at()` while the part renders fine alone.
- OpenSCAD trig takes degrees. Helical/herringbone/bevel: PolyGear, render-tested.
  Why and what failed: details §5.

## 6. `assembly.scad` — MODE switch

**Copy `templates/assembly.scad`.** Parts come in with `use`, never `include` (include
runs the part's top-level call again: a stray copy at the origin). The two guarded
lines are mandatory; a plain `MODE = 1;` defeats `-D` and every positioned part
becomes the whole assembly:

```openscad
MODE = is_undef(MODE) ? "assembly" : MODE;
PART = is_undef(PART) ? "" : PART;
module part_by_name(name) {
    if (name == "rear_jackshaft") rear_jackshaft();
    else assert(false, str("Unknown part in layout: ", name));
}
if (MODE == "assembly") { at("rear_jackshaft") rear_jackshaft(); }
else if (MODE == "part") { at(PART) part_by_name(PART); }
```

End assembly mode with a BOM `echo()`. NopSCADlib projects can use its BOM tooling
instead (details §6).

Anything that moves (hinge, gear, slider) is declared in `joints.json`; the validator
sweeps it (`mechanics`). Every motion entry needs a `drivers` list:

```json
{"contacts": [{"pair": ["box", "lid"], "joint_type": "hinge", "expected_interference_mm": [0, 0.05]}],
 "motion": [{"id": "lid_open", "range_deg": [0, 110], "step_deg": 2.0,
   "drivers": [{"part": "lid", "type": "revolute", "axis": [-1, 0, 0], "origin": [0, 60, 20], "ratio": 1.0}]}]}
```

`axis`/`origin` are assembly coordinates and +angle turns right-handed about `axis`: a lid
hinged on its back edge (y = 60) opens upward with axis −X; +X swings it into the box.
Meshing external gears need opposite-sign `ratio` (1.0 and −0.5); `prismatic` takes mm per
degree. Undriven parts are static; contact pairs may overlap only within their range.
`min_clearance_mm` (default 0) applies to every pair, declared contacts too, unless a contact
states its own `"min_clearance_mm"` (e.g. 0 for a hinge pin; `limits.lock` holds it).

## 7. Validation cycle (every part and the assembly)

`scad-check validate --all` renders every `parts/*.scad` and the assembly
and prints one `CHECK_RESULT <gate>=PASS|FAIL|SKIP|INCONCLUSIVE|ADVISORY` line per gate
and a `COVERAGE:` line. Read those lines, not just the exit code. What each gate
catches, tolerances, field semantics: `references/validation.md`.

- **FAIL** — fix the model at the source. Never loosen an `assert()`, tolerance,
  threshold or declaration to make it pass. Gate limits (`max_gap`, `max_deg`, clearance,
  `safety`, `EXPECTED_BBOX_TOL`, `NO_*` opt-outs) are the user's: `limits.lock` pins them
  (`scad-check check-limits approve --quote "<their words>"`, gate `limits`, R-26). A FAIL against a
  limit marked estimate / ◇ is an OPEN QUESTION for the user, never an edit.
- **SKIP / not-applicable** — the declaration or file it needs is absent; add it if
  it should apply. A SKIP is not a pass.
- **INCONCLUSIVE** — the check ran and could not answer. Never read it as success.
- **After any geometry fix, re-run the whole cycle**, not only the check you were
  fixing; one fix silently breaking another is how the connectivity bug was born.

Then render a preview and look at it:
`openscad --backend=Manifold --render -o build/preview.png --imgsize=1200,900 --autocenter --viewall assembly.scad`

**Approved numbers (P5).** Multi-part project: put the size and through-hole count the
user agreed to in `acceptance.json` (`{"parts": {"plate": {"bbox": [40, 20, 5],
"through_holes": 2}}}`), show it, and after their yes run
`scad-check acceptance approve --quote "<their exact words>"` (one whole message, or one whole line of it, ≥ 8 characters for the stop hook), then `scad-check acceptance emit`
prints the declaration lines. A failing part is fixed in the geometry, never in its
comment. You cannot approve your own numbers.

Not gated: `scad-check check-printability` (advisory, run by hand with `--stl`). Strength is gated only
for declared inserts and `loads.json` cases (`strength`, P24): a beam check, not FEA.

## 8. Final report

Run `scad-check check-rules` (the second command above) and cite its **full** output,
including your done / skipped / not-applicable verdict for every MANUAL rule. Then:
files created or changed; BOM split Printed / Purchased; critical dimensions from the
calculation table; open `PATIKRINTI` items; print orientation per part; the
confidence tier reached (`../openscad-cad/references/confidence-tiers.md`).

A real bug found and fixed this session (wrong test, false pass, hang, wrong claim):
register it in `../INCIDENTS.json` via `scad-check incidents add --title ... --where ... --symptom ... --root-cause ... --fix ...` before finishing.
Something the design did not think of (the user or a print caught it, not a check): add one line
to `references/design_constraints.md` **at once**, before fixing it, with its check or "manual".

## Generator (parametric parts)

If the request fits one of the 8 shapes (plate, plate_with_holes, bracket_l, box, lid,
boss, hole_pattern, snap_hook) or the composite `box_with_lid` (2-part enclosure with
optional corner screws), do not hand-write the `.scad`. Write `requirements.json` and
run:

    scad-check emit-part requirements.json --output parts/<part>.scad

For `kind: "box_with_lid"`, pass `--output assembly.scad`. It emits `parts/box.scad`,
`parts/lid.scad`, `assembly.scad` and `joints.json`. The generator writes `// EXPECTED_*`
declarations from the same parameters. Schema: `gen/schema.json`. If `kind` does not fit,
use `custom` (hand-written, declarations required).

Working example of each kind: `tests/genkit/fixtures/`.

## Requirements and release (`scad_tests.json`)

List the user's requirements in `scad_tests.json` (each points at an existing check; no limits in it),
then `scad-check test` (validate --all + coverage matrix). Show the matrix; after the user's yes run
`scad-check approval approve --quote "<their words>"`. Report at most `PROPOSED_COMPLETE`: only
`scad-check release-gate --profile <name>` (fail-closed) may say `COMPLETE`. The stop hook is fail-open
and HMAC receipts are not independent proof (same OS rights). Details: `references/validation.md` §
Project tests.

## Reference files

| Need | File |
|---|---|
| Reasons, incident history, longer examples for each section | `references/workflow_details.md` |
| What each gate catches, declaration fields, exit codes | `references/validation.md` |
| Which check applies now | `references/validation_decision_tree.md` |
| Working example to copy | `references/examples.md`, `examples/gear_reduction/` |
| Stage 0 spec schema, printed vs purchased | `references/intake_and_analysis.md` |
| Planning method | `references/planning.md` |
| Motion, fit clearances | `references/mechanics_and_motion_planning.md` |
| What to re-check after an edit (`scad-check check-dependencies --change VAR`) | `references/change_propagation.md` |
| Vitamins and BOM | `references/hardware.md` |
| Why rules drift, rules manifest | `references/rules_enforcement.md`, `rules_manifest.yaml` |
| Templates | `templates/` (plan, part, layout, assembly, joints, bores, attachments, fusions, service_envelope) |
| Every script and what it needs | `references/workflow_details.md` § Reference files |
