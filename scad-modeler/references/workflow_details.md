# scad-modeler — full workflow detail (the "why" behind SKILL.md)

SKILL.md holds the rules and commands; this file holds the reasoning, incident
history, longer examples and the full reference-file index that used to live in
SKILL.md (moved verbatim 2026-11-01, P18: agents read SKILL.md on every run and it
was 56 KB, ~14k tokens). Section numbers match SKILL.md. Read the section you need.



For a single self-contained part, use `openscad-cad` directly — this skill is for
assemblies where multiple parts must fit together correctly (gear meshes, bearing
press-fits, shaft alignments), where a wrong number means two parts collide or a
gear pair doesn't mesh, not just "the pocket is 2mm too small."

**Not sure which skill to load, or where a fact lives? See `../references/retrieval.md` — the routing table (skill choice, passport format, abstention).**

## Contents

- You are not done until these two commands have run
- 0. Before anything else: read project facts
- 0.5. Planning (mandatory before §1, for any assembly with 3+ parts or a genuinely uncertain architecture)
- 0.6. Physical assembly narrative (mandatory before geometry, per feature that interfaces with a bearing/shaft/fastener/purchased part or shares a `union()` with another feature)
- 1. Calculation table (mandatory, before writing any geometry)
- 2. `params.scad` — all dimensions, one place
- 3. `layout.scad` — where each *part* sits in the assembly
- 4. Part files — local coordinates, no assembly-level transforms
- 4.5. Purchased hardware — position it too, not just its cavity
- 5. Gears: use BOSL2, do not hand-write involute math
- 6. `assembly.scad` — MODE switch
- 7. Validation cycle (mandatory, every part and the full assembly)
- 8. Final report
- Reference files
- You are not done until these two commands have run
- 0. Before anything else
- 0.5. Planning (3+ parts, or an uncertain architecture)
- 0.6. Physical assembly narrative (per feature touching a bearing, shaft, fastener, purchased part, or sharing a `union()`)
- 1. Calculation table (before any geometry)
- 2. `params.scad` — every dimension, one place
- 3. `layout.scad` — where each part sits
- 4. Part files — local coordinates
- 4.5. Purchased hardware — position its body, not just its cavity
- 5. Gears: BOSL2, never hand-written involute math
- 6. `assembly.scad` — MODE switch
- 7. Validation cycle (every part and the assembly)
- 8. Final report
- Generator (parametric parts)
- Requirements and release (`scad_tests.json`)
- Reference files

## You are not done until these two commands have run

```
S=~/.claude/skills/scad-modeler/scripts       # the skill's scripts, not the project's
bash $S/validate_scad.sh --all                # from the project root
$(bash $S/); $S/scad-check check-rules --project-dir .
```

Exit 0 = every executed check passed (the last line counts the not-applicable ones);
1 = a check failed; 2 = `NOT VERIFIED`, a check could not determine its answer, which
is never a pass; 5 = environment.

If `validate_scad.sh` prints `CHECK_RESULT env=FAIL` (exit 5), the machine is missing
a legacy implementation module, OpenSCAD, or a library the project includes -- or the installed
library is not the version in the project's `libs.lock` -- and nothing it could
report would be about the geometry. Stop there: show the user the `ENV_FAIL:` lines
and their fix (usually `bash scripts/setup_env.sh`), and report no PASS/FAIL.
Once a project validates, pin its libraries: `scad-check env-gate --project-dir . --write-lock`.
A newer BOSL2 dropped `worm_gear_thickness()` and silently moved a gear's bore; the lock
turns that into env=FAIL instead of a wrong STL.

Then paste BOTH outputs into your final report. Everything below explains *why*;
this box is the *what*, and it is first because it is the one thing that must not be
skipped.

**Measured, 2026-09-12.** An agent was given a precise part spec. It declared its
dimensions correctly, then ran ONE checker by hand (`scad-check check-bore-reachability`, twice),
and delivered a part that `scad-check check-connectivity` would have failed instantly as *3
disconnected bodies*. It never ran `validate_scad.sh --all` and never ran
`scad-check check-rules`. Both were already marked mandatory — at lines 466 and 600 of an
830-line document, which is where a mandatory step goes to be skipped.

A part is not finished because you believe it is right. It is finished when the
pipeline has run and you have quoted what it said.

---
## 0. Before anything else: read project facts

Check the project's design docs (`CLAUDE.md` under Claude Code, `AGENTS.md`, or a
project `README`/`design_decisions.md`) for already-decided
facts: motor/component specs, gear ratios, tolerances, design decisions. Don't ask the
user to repeat facts that are already written down. If a needed fact is missing, ask
once rather than guessing — a wrong bearing bore or shaft diameter is not something a
render will catch; it only shows up when the part doesn't fit.

**Query `../INCIDENTS.json` now — `scad-check incidents list` first, then `scad-check incidents search <term>` for entries that match
what you are about to build.** Not after something breaks. A bug logged there
and never re-read before writing similar geometry is a bug that will recur —
confirmed: the same "margin measured to a tower's center instead of its edge"
mistake was made on three separate towers in one project before it was actually
generalized, and a wall-clearance formula repeated the identical reasoning error
a session later even though an earlier instance of it was already logged. Logging
a root cause is not the same as having fixed the reasoning that produced it; only
actually reading the log before writing the next similar feature closes that gap.

**Query via `scad-check incidents`, do not read the whole JSON file.** `scad-check incidents list`
prints a compact ~110-line index (`ID | date | title`), and `scad-check incidents search <term>`
or `scad-check incidents show <ID>` returns only the matching structured records.
Opening the whole log to find the three entries that matter pays 20k tokens for 200 tokens of value,
and measured on 2026-09-12 that cost is real (see `golden_scad/KOSTAI`; context files
run +20% with no correctness gain, arXiv 2602.11988). Because entries live in structured JSON
(`../INCIDENTS.json`), IDs and fields never drift when new incidents are added.

**New designs only** — before §0.5, run the intake/analysis stage: turn the
user's brief (plus info gathered from other AIs) into
`requirements.json`/`design_manifest.json` (gated by `scad-check check-intake`),
classify every component **printed vs purchased** (bearings, shafts,
fasteners are vitamins — never printed), and retrieve **2–3 similar past
variants** to adapt instead of starting from zero. Details:
`references/intake_and_analysis.md`; where it sits in the workflow:
`references/validation_decision_tree.md`.

## 0.5. Planning (mandatory before §1, for any assembly with 3+ parts or a genuinely uncertain architecture)

Don't write a single formula in §1 until the mechanical concept is settled
and every part's dependency order is sketched — a real project's calculation
work was wasted because architecture was decided *during* detailed
calculation, not before it (`../INCIDENTS.json`, 2026-08-18). Full workflow,
templates, and why (with correctly-scoped citations — the popular "10x-100x
cheaper to fix early" curve is software-cost data, not mechanical, and
shouldn't be cited as if it were) are in `references/planning.md`. Skip this
step only for a 1-2 part assembly with an already-obvious architecture.

Write it into `templates/plan.md` — copied to the project as `plan.md` —
because prose here is advice a model can skip under pressure; a script that
fails §7 isn't. `scad-check check-plan` fails if fewer than 2 architecture
options are listed with no declared exemption, if no `Decision` row is
confirmed, or if `layout.scad` names a part the plan never mentions — that
last one catches a part invented later, during detailing, that skipped
planning entirely, which is the failure mode that actually happened.

## 0.6. Physical assembly narrative (mandatory before geometry, per feature that interfaces with a bearing/shaft/fastener/purchased part or shares a `union()` with another feature)

Planning (§0.5) settles the architecture once, up front. This is different
and ongoing: apply it *every time* you're about to write geometry for a
feature matching the trigger above, throughout §4 — it's a per-feature gate,
not a one-time project step, despite living in the numbering up here for
visibility.

The checks in §7 verify that a model is *internally consistent* — the
mesh is watertight, a hole measures its declared diameter, separate parts
don't collide in their final position. None of that verifies the model is
*physically realizable*: whether it can be assembled, whether a purchased
component can actually be installed, whether two features that happen to
share one printed part collide with each other. A design can pass every
check in §7 and still be impossible to build — confirmed repeatedly in one
project (`../INCIDENTS.json`, 2026-08-19, three separate entries): a
belt-and-pulley stage that passed every geometry check but could never
physically be tensioned onto two fixed, non-adjustable pulleys; three
bearing bores that measured correctly but were sealed behind unbored
material with no path to the outside; a bearing tower that overlapped a
motor mount by 419mm³, invisible because both lived inside the same part's
`union()`. All three shipped as "done" before a human looked at the
physical mechanism and said, in effect, "I don't believe this will work" —
and was right each time.

Before writing the geometry for any such feature, answer in writing (a few
sentences in `calculations.md` or the plan, not a formal document):

- **Insertion path**: how does the physical bearing/shaft/fastener/belt
  actually get into this feature after the part is printed? Trace the
  literal path from outside the part to its final seated position, and
  confirm the material removed along that path is enough for it to travel
  the *whole* path, not just reach its final position — a hole that's the
  right diameter *at the seat* proves nothing about whether anything is in
  the way *between* the seat and the outside.
- **Shared-part neighbors**: what other named sub-features live inside the
  same `union()` as this one? What is the actual physical envelope (not
  the nominal/rounded one) of each, and do their envelopes overlap given
  the *current* position parameters — re-check this any time a position
  parameter either one depends on changes, even for an unrelated reason.
- **Retention**: once assembled, what actually stops this part from moving
  in the direction it's *not* supposed to move (axially, radially, under
  the actual load this mechanism sees — thrust from a worm gear, vibration,
  impact)? A shoulder that stops motion in one direction is not retention;
  it's half of retention.
- **Purchased-part fit**: if this interfaces with something not modeled as
  its own solid (§4.5 covers modeling it as a NopSCADlib vitamin — do that
  where practical), what installation step does that specific real object
  require (thread a belt around fixed pulleys, press a bearing past a
  shoulder, engage a set-screw) that geometry alone won't reveal?

On the **Purchased-part fit** bullet specifically: if the fit is
load-bearing or precision-sensitive (a bearing press fit, a structural
pin — not a generous loose-clearance hole) and `scad-check env-gate` finds no
calibration profile, PROPOSE printing a `calibration_coupon()` (R-14,
`openscad-cad` SKILL.md §4.5, `references/patterns.scad` Pattern 5)
before committing to the final dimension, on your own initiative — don't
wait to be asked and don't silently default to an uncalibrated guess.

**Turn every answer above into a declaration. This is not optional.** Those four
questions are exactly the inputs §7's physical-reality checks need, and a narrative
that stays prose is checked by nothing:

| The narrative answer | Becomes | Read by |
|---|---|---|
| Insertion path | `bores.json` — start/end axis segment per bore; `scad-check bore-candidates --scad parts/X.scad` writes it from the CSG tree (every subtracted cylinder), you delete what is not a bore | `scad-check check-bore-reachability` |
| Shared-part neighbors | `fusions.json`, and `// EXPECTED_BODIES: N` for a part that is meant to be one body | `scad-check check-subfeature-overlap`, `scad-check check-connectivity` |
| Retention | `attachments.json` — where material must exist for the fastener; `"to": "<part>"` names what it fastens to. Every part needs at least one joint (contact, attachment, or `// NO_JOINT: <reason>`) | `scad-check check-attachment`, `scad-check check-joint-graph` |
| Purchased-part fit | `joints.json` — declared contact, `expected_interference_mm`, `derivation` | `scad-check check-collisions`, `scad-check motion-sweep` |

Copy the templates from `templates/` into the project root and fill them in;
`scad-check check-collisions` prints a paste-ready `joints.json` stub when it finds a
candidate intentional touch, and it now runs even without a declaration, so the first
one is cheap to produce.

**A project with parts but no declarations ran 8-10 of its 18 checks as SKIP** and
still ended with `"All validations passed."`. Since P15 (2026-11-01) every part must
declare its size and through-holes (`declarations=FAIL` otherwise), a 3+-part project
without plan.md fails `plan`, and the last line only says "All executed checks passed"
with the not-applicable count next to it. Measured 2026-09-12 across 11 real projects: **0 had** `bores.json` or
`attachments.json`, so the two checks this section credits with closing the gap had
never once run on real work. The gap was not in the checkers — it was that nothing
in this workflow ever asked for their input.

This step exists because the failures above were not geometry mistakes —
the numbers were often internally consistent — they were physical
assembly steps nobody had described in words before writing the code that
was supposed to enable them. Skipping this because "the geometry checks
will catch it" is exactly the mistake that produced all three incidents
above — and §7 now closes two of the three with a real automated check
(`scad-check check-bore-reachability`, `scad-check check-subfeature-overlap`), not just
this narrative step; the belt/pulley case stays a judgment call no script
can make.

## 1. Calculation table (mandatory, before writing any geometry)

Write a Markdown table before touching OpenSCAD:

| Part | Formula | Value | Status |
|------|---------|-------|--------|
| Stage 1 ratio | driven_teeth / driver_teeth | 66/11 = 6.00 | OK |
| Center distance 1 | (T1+T2) × mod / 2 | (11+66)×1.0/2 = 38.5mm | OK |
| Bearing bore | per datasheet | 10mm | PATIKRINTI |

Mark anything not sourced from a datasheet/spec/prior decision as `PATIKRINTI` (verify)
— don't silently treat a guess as a fact. Resolve every `PATIKRINTI` (ask the user, or
look it up) before moving to step 2. This table becomes part of the final report.

## 2. `params.scad` — all dimensions, one place

One file, at the project root, containing every dimension used anywhere in the
assembly: component specs (motor, bearings, off-the-shelf parts), gear parameters,
tolerances, and everything derived from the calculation table above. Nothing in any
part file should be a bare number that isn't either a genuinely local/cosmetic detail
(a fillet radius on one specific part, say) or traceable back to this file.

Add `assert()` for anything that must hold for the design to make sense — a gear
ratio near a target, a positive wall thickness after clearance is subtracted, a
bearing bore that's actually bigger than the shaft it rides on. This isn't
decoration: `assert()` is a real top-level OpenSCAD statement (confirmed working)
and it stops the render with a clear message instead of silently producing a part
that's subtly wrong.

```openscad
// params.scad
$fa = 2; $fs = 0.3;
global_clearance = 0.2; // mm, general running clearance

// Motor: RS-550S (datasheet)
motor_d = 36; motor_l = 57; motor_shaft_d = 3.175;

// Gearing (module 1.0 throughout)
gear_module = 1.0;                     // NOT `module` -- that's an OpenSCAD keyword
pinion_teeth = 11; spur_teeth = 66;
ratio_1 = spur_teeth / pinion_teeth;
center_distance_1 = (pinion_teeth + spur_teeth) * gear_module / 2;

assert(ratio_1 > 5.5 && ratio_1 < 6.5, "Stage 1 ratio drifted from target ~6:1");
```

**A margin/wall-thickness assert must account for every clearance term the
geometry actually applies, not just nominal dimensions.** Confirmed real
failure mode (INCIDENTS.json, 2026-08-18): an assert computed a wall
thickness from nominal pitch/OD alone and reported a "safe" ~1.6mm margin,
while the geometry-cutting code separately added two clearance terms
(spin clearance, press-fit allowance) the assert never saw — the real,
clearance-inflated wall was ~1.2mm. `scad-check check-margin-provenance`
(auto-run via `validate_scad.sh --all`, R-15) catches this: it flags an
assert whose formula omits a `_clearance`/`_fit`/`_bias`/`_offset`/
`_backlash`-suffixed variable that a part file applies directly to one of
the assert's own dependencies. If a specific clearance term genuinely
doesn't apply to a given assert, say so explicitly with `// MARGIN_EXCLUDES_OK: <clearance_var>` rather than leaving the gap silent.

**A second, independent way the same failure shows up: an assert checks
the WRONG variable entirely, not just an incomplete formula.** Confirmed
real failure mode (INCIDENTS.json, 2026-09-02, `nas_deck_v3`): a new,
more-specific local variable (`_deck_socket_depth`) was introduced for
geometry, but the assert meant to guard it kept referencing the older,
same-family global (`_socket_depth`/`post_socket_depth`) instead — a
"passing" assert that proved nothing about the value actually cut.
`scad-check check-margin-provenance`'s second detection mode (also 2026-09-04)
flags this: any geometry-consumed, dimensionally-named local variable
with no assert of its own, where a same-family sibling variable *does*
have one. Same `// MARGIN_EXCLUDES_OK: <var>` opt-out applies.

**When one `params.scad` value is consumed for a hardware-fit purpose in
more than one place, declare each context explicitly instead of assuming
one checked context covers the rest.** Confirmed real failure mode
(INCIDENTS.json, 2026-08-18): a single `axle_d` fed both a diff-side output
stub (photo-measured, fine at 6mm) and a wheel-hub bearing bore (a fixed
5mm-ID bearing, incompatible with 6mm) — only the diff-side context was
ever verified, and the incompatibility went unnoticed until someone
traced both ends of the shaft by hand. Opt in with `use_param()` (defined
once, as a no-op, in `params.scad` itself):

```openscad
// params.scad
module use_param(name, context, constraint) {} // no-op; a marker for
                                                 // scad-check check-param-context

axle_d = 5;
```

```openscad
// parts/wheel_hub.scad
use_param("axle_d", "wheel_hub_bearing_end", "press_fit_MR105_bore5mm");
assert(axle_d <= 5, "axle_d must fit through the MR105 bearing's 5mm ID");
```

`scad-check check-param-context` (auto-run via `validate_scad.sh --all`, R-16)
finds every parameter name declared via `use_param()` in two or more
distinct contexts and fails any context whose own file has no matching
`assert()` — one verified context proves nothing about the others.
No-op if the project never declares `use_param()` at all.

## 3. `layout.scad` — where each *part* sits in the assembly

This is for positioning separate, independently-printed parts relative to a shared
assembly coordinate system (e.g. "the motor mount sits 63mm behind the diff
housing") — a different problem from positioning a *feature within* a single part
(a boss on one housing), which is §4's job.

Define the coordinate system explicitly (origin, axis directions) as a comment, then
a lookup table + `at()` module:

```openscad
// layout.scad
include <params.scad>

// Origin: center of rear differential, on axle centerline. X=right, Y=front, Z=up.
LAYOUT = [
    ["rear_diff_housing", [0, 0, 0], [0, 0, 0]],
    ["rear_jackshaft",    [0, -center_distance_1, 0], [0, 0, 0]],
];

function layout_pos(name, i=0) = i >= len(LAYOUT) ? undef :
    LAYOUT[i][0] == name ? LAYOUT[i][1] : layout_pos(name, i+1);
function layout_rot(name, i=0) = i >= len(LAYOUT) ? undef :
    LAYOUT[i][0] == name ? LAYOUT[i][2] : layout_rot(name, i+1);

module at(name) {
    pos = layout_pos(name); rot = layout_rot(name);
    assert(pos != undef, str("Layout entry not found: ", name));
    translate(pos) rotate(rot) children();
}
```

(Verified: this recursive-lookup pattern and the bare `assert()` both run correctly
under the installed OpenSCAD.)

## 4. Part files — local coordinates, no assembly-level transforms

**Before writing your first part, open `references/examples.md` and `examples/gear_reduction/`.**
102 lines, validates clean, and shows the file layout, the `at()` lookup and the MODE
switch as working code. Copying beats reconstructing.

One file per part. Each part is modeled around its own sensible local origin (a
bearing bore center, a mounting face) — never `translate()`/`rotate()` the whole
part inside its own file; that's `layout.scad`'s job via `at()`. State the local
origin and intended print orientation in a comment at the top.

**For features *within* a part** (a boss on a face, a hole on a corner, ribs), prefer
BOSL2's attachment system over hand-computed `translate()` offsets.

Confirm BOSL2 is actually installed before relying on it — `scad-check env-gate` reports it, searching the platform's real library locations
and `$OPENSCADPATH`. It checks for `std.scad`, not just a folder named `BOSL2`,
because a directory with the right name is not evidence of a working install: on
one machine that folder once held a single stray `gears.scad`, `include
<BOSL2/std.scad>` failed to resolve, and the failure only surfaced mid-render
(`references/setup-notes.md`). If doctor reports it `INCOMPLETE`, fix it with
`git clone https://github.com/BelfrySCAD/BOSL2.git` into the library directory
doctor names.

**Every number that came from a spec, a brief, or a calculation goes into the file as
a DECLARATION — not just as code.** Mandatory for any part whose size, or whose
fit-critical round features, were *specified* rather than chosen here:

```openscad
// EXPECTED_BBOX: [33.595, 33.595, 46]        // the spec's numbers, verbatim
// EXPECTED_HOLE: [0, 0, 5.5, "Z", 5.2]       // one per specified bore
// EXPECTED_THROUGH_HOLES: 4                   // bores that must go all the way through
```

Then `scad-check check-dimensions` and `scad-check check-features` verify the RENDERED part against
them on every run, and a deviation is caught by code instead of by eye.

Why this is not optional: those two checks run ONLY when a part declares them, and
measured 2026-09-12 nothing declared them unless told to. Four recreation attempts were
given a spec with the exact numbers written out; three produced parts that violated them
(Z at 10 instead of 46; Y at 38.8 instead of 33.6; X at 61 instead of 7), and **no arm's
tooling caught a single one** — the numbers were in the prompt and nowhere in the model.
A spec that lives only in prose is not checked by anything.

The rule in one line: **if a number came from outside, it becomes a declaration.**

## 4.5. Purchased hardware — position it too, not just its cavity

A bearing, motor, or screw's *cavity* gets checked (`EXPECTED_HOLE`), but
its own physical body is invisible to every check in §7 unless it's
positioned as real geometry somewhere — this skill's whole validation chain
only ever looks at `parts/*.scad`. Use
[NopSCADlib](https://github.com/nophead/NopSCADlib)'s real, dimensionally-
accurate solid models ("vitamins": `ball_bearing()`, `screw()`, `NEMA()`,
`BLDC()`, ...) instead of skipping this or hand-drawing a placeholder —
confirmed working end-to-end (2026-08-19): a positioned `ball_bearing()`
correctly passed `scad-check check-collisions` against a correctly-sized housing
pocket and correctly failed against a wrong one, no changes needed to the
checker itself. See `references/hardware.md` for setup, the vitamin file
naming convention, and the §8 BOM split (Printed vs. Purchased).

```openscad
include <BOSL2/std.scad>

cuboid([housing_w, housing_d, housing_h]) {
    attach(TOP) cyl(h=boss_h, d=boss_d, anchor=BOTTOM);       // boss on top face
    attach(TOP+FWD+RIGHT) screw_hole();                        // corner feature
}
```

Named anchors (`TOP`/`BOTTOM`/`LEFT`/`RIGHT`/`FWD`/`BACK`, combinable with `+` for
edges/corners) are less error-prone than recomputing `width/2 - offset` by hand at
every call site. Gotcha: chaining `attach()` calls without a `{ }` block attaches the
second one to the *first child*, not back to the parent — always use the block form
when attaching more than one feature.

See `templates/part_template.scad`.

## 5. Gears: use BOSL2, do not hand-write involute math

**Do not write a custom involute gear generator.** A from-scratch implementation was
tried and tested for this project already — it failed on two separate points: a
parameter literally named `module` (an OpenSCAD reserved keyword — this is a hard
parse error, confirmed), and mixing radians into `tan()`/`cos()`/`sin()`, which in
OpenSCAD always take **degrees** (confirmed: `tan(20)` = 0.364 correct, but
`tan(20*PI/180)` = 0.0061 — wrong by ~60x). Involute tooth geometry is exactly the
kind of math where a subtly wrong angle produces a tooth that *looks* plausible in a
render but doesn't mesh correctly — the failure mode is invisible until you either
measure carefully or print two parts and try to mate them.

BOSL2's `gears.scad` (part of the full install above) has this solved, including automatic
profile-shift correction for low tooth counts (relevant here — an 11-tooth pinion is
exactly the range prone to undercutting without it):

```openscad
include <BOSL2/std.scad>
include <BOSL2/gears.scad>

spur_gear(mod=gear_module, teeth=pinion_teeth, thickness=15,
          shaft_diam=motor_shaft_d, pressure_angle=20, backlash=0.15);
```

Use `gear_dist(mod=gear_module, teeth1=t1, teeth2=t2)` for center distances instead
of the hand-rolled `(T1+T2)*mod/2` formula once profile shift is involved (the plain
formula is fine for equal/standard gears, but stops being exact once BOSL2's
`profile_shift="auto"` kicks in for small tooth counts).

**`layout.scad` needs both BOSL2 includes too, even though it never calls a
gear function directly.** BOSL2 redefines `translate()`/`rotate()` to track
internal special variables (`$transform`, and `gears.scad`'s own
`$parent_gear_*` set) that `spur_gear()` reads internally; a module's
`translate()`/`rotate()` binding is fixed at the scope where the module is
*defined*, not where it's called from, so `at()`'s own plain
`translate()`/`rotate()` in `layout.scad` won't see them unless
`layout.scad` itself has `include <BOSL2/std.scad>` and `include
<BOSL2/gears.scad>` at its own top level — a part file's own BOSL2 include
does not help, since `assembly.scad` only `use`s part files, and `use`
never propagates a file's top-level variable assignments. Without this,
`--hardwarnings` turns "Ignoring unknown variable" into a hard render
failure, but only when going through `at()` — the part file rendered
standalone looks fine, which is what made this easy to miss (confirmed
directly building `scad-modeler/examples/gear_reduction/`, `INCIDENTS.json`
2026-08-19).

If BOSL2 truly isn't available, MCAD's `involute_gears.scad` is another tested
option -- but check it's a complete install first (`scad-check env-gate` reports it; a
partial MCAD drop-in has been found in the wild more than once). Either way: a
tested library beats a fresh implementation, every time, for gear math.

For **helical, herringbone or bevel** gears specifically, consider
[PolyGear](https://github.com/dpellegr/PolyGear) instead. Its README claims
"full control of the involute tooth profile, including pressure angle, backlash,
variable helix angle, addendum, dedendum and profile shifting", with the helix
angle variable *along the axis* so straight/spiral/herringbone/zerol are one
parameter sweep, all emitted as a single polyhedron. BOSL2 covers straight spur
gears well and is what has actually been test-rendered here, so it stays the
default -- switch only for a profile it handles poorly, and render-test before
trusting the result.

## 6. `assembly.scad` — MODE switch

Import each part file with `use`, **not** `include`. Every part file ends with an
unconditional top-level call to its own module (see §4/template — that's what makes
it render standalone). `include`-ing it into `assembly.scad` runs that call TOO, in
addition to the positioned `at(...)` call below — silently doubling that part's
geometry in the assembly (confirmed by reproducing it: an `include`d part renders
once unpositioned at the origin and once at its real `at()` position; switching the
same line to `use` removes the stray copy, and the part's own internal top-level
variables still resolve correctly inside its module even though `use` doesn't export
them into `assembly.scad`'s namespace — verified both ways with a minimal repro).

```openscad
// assembly.scad
include <layout.scad>
use <parts/rear_diff_housing.scad>
use <parts/rear_jackshaft.scad>

MODE = is_undef(MODE) ? "assembly" : MODE; // set via -D 'MODE="part"' -D 'PART="name"'
PART = is_undef(PART) ? "" : PART;

// Modules aren't values in OpenSCAD, so PART needs an explicit name dispatch --
// there's no way to look a module up by string and call it directly.
module part_by_name(name) {
    if (name == "rear_diff_housing") rear_diff_housing();
    else if (name == "rear_jackshaft") rear_jackshaft();
    else assert(false, str("Unknown part in layout: ", name));
}

if (MODE == "assembly") {
    at("rear_diff_housing") rear_diff_housing();
    at("rear_jackshaft")    rear_jackshaft();
} else if (MODE == "part") {
    at(PART) part_by_name(PART); // e.g. -D 'MODE="part"' -D 'PART="rear_jackshaft"'
} else if (MODE == "exploded") {
    // same as assembly, but with an extra offset per part along its natural axis
}
```

`MODE="part"` is also how you export each part *positioned* in assembly coordinates
for the collision check in §7 — render once per part name with that `-D` pair, not
from the unpositioned part file directly.

Emit a BOM via `echo()` at the end of assembly mode (part name, material, quantity).

**Copy `templates/assembly.scad` rather than writing this file from memory.**
The two guarded lines are not stylistic: a plain `MODE = 1;` (or
`MODE = "assembly";`) reassigns the variable and silently defeats the `-D` that
drives the positioned render, so every "part" comes out as the whole assembly.
Measured on `server_rack_modular_v4`: 17 positioned STLs of ~12.5MB each and
136 collision reports of `penetration depth 170.000 mm` — all meaningless.
`validate_scad.sh` now detects this and refuses to run the collision checks, but the
fix belongs here, in the file.

If a project already uses **NopSCADlib**, don't hand-roll this: it provides
tools for BOMs, printed-part STLs, routed-part DXFs, and assembly manuals with
exploded views derived from OpenSCAD comments (verified against its README,
2026-08-18). That covers this section and §8's exploded views outright. Adopting it is a whole
framework, not a drop-in, so it's a project-level decision — but for a
multi-part assembly that needs real build documentation it is the cheaper path.

## 7. Validation cycle (mandatory, every part and the full assembly)

```bash
bash scripts/validate_scad.sh --all
```

Renders every `.scad` under `parts/` plus `assembly.scad`, checks the OpenSCAD
install, and fails loudly on an empty STL. It prints one
`CHECK_RESULT <name>=PASS|FAIL|SKIP` line per gate — **read those lines, never the
bundle exit code alone** (the bundle fails if any inner gate failed).

### What each gate catches

In execution order, with the failure each one exists to catch:

| Gate | Catches |
|---|---|
| Analytic pre-flight | `assert()` failures in `params.scad`, evaluated at near-zero cost before any render. **Write an `assert()` for every relationship boundable in closed form** (two circles: `r1+r2 > center_distance`; two boxes: interval separation on one axis; coaxial: axial clearance) *before* writing the geometry that depends on it — cheapest check in the chain, runs first. |
| `scad-check check-assumptions` | An unresolved `Criticality: Critical` row in `calculations.md`. |
| `scad-check check-service-envelope` | A `service_envelope.md` with a blank field. |
| `scad-check check-connectivity` | A printed part that renders as more than one disconnected solid — a fix to one collision silently breaking contact elsewhere. Default on, no declaration needed; `// EXPECTED_BODIES: N` only for a part genuinely meant to be N shells. |
| `scad-check check-dimensions` | A part that renders and *looks* right but is the wrong size. Required: `// EXPECTED_BBOX: [40, 20, 15]` (or `// NO_BBOX: <why>`). Tolerance is derived from the part's own facet resolution, not fixed. |
| `scad-check check-features` | A round fit-critical feature being undersized **across flats** (the dimension a shaft binds on) — invisible to the bbox. Opt-in via `// EXPECTED_HOLE: [0, 0, 5, "Z", 8.0]`. |
| `scad-check check-topology` | A bore that is blind or sealed by a thin skin (B class, 16/95 incidents) — bbox, connectivity and `EXPECTED_HOLE` slices all miss it. Counts through-holes as mesh genus = (2·components − χ)/2. Required: `// EXPECTED_THROUGH_HOLES: N` (or `// NO_THROUGH_HOLES_CHECK: <why>`). Genus counts *handles*: a through-slot or ring counts 1, two crossing bores can count more — declare the topological number. |
| `scad-check check-scad-lint` | Static, always on. (1) A module argument with a numeric default that one call computes while another call omits it (beam `len = 211` vs computed 216.5) — make it `undef` + `assert`. (2) A rounded standard in a variable named for it: 1U 44.45, inch 25.4, 19" panel 482.6, EIA hole pitch 15.875. |
| `scad-check check-collisions` | Unintended interference / insufficient clearance between separately-exported parts. Reports three verdicts: unintended interference (fail), candidate intentional touch (fail + paste-ready `joints.json` stub), near miss (non-fatal note), declared contact (range-checked). |
| `scad-check motion-sweep` | A static pose that is clear at 0° and clashes at 37°. Needs a `motion` block in `joints.json` — axis, origin, `ratio` per driver. **Meshing external gears need opposite, nonzero ratio signs.** Sampling, not proof. |
| `scad-check check-bore-reachability` | A bore that is a fully enclosed internal cavity — `body_count==1` and `is_watertight==True` both stay clean while the part is unassemblable. Needs a project-root `bores.json`; picked up automatically once that file exists. |
| `scad-check check-attachment` | A part that has nothing on it to attach *with* — a bare platform with no bosses, flanges or holes. Passes every other gate here (one solid, right size) while being impossible to fasten to anything. Opt-in via a project-root `attachments.json` declaring each fastener's point. |

Then render a preview and actually look at it:

```bash
openscad --backend=Manifold --render -o build/preview.png --imgsize=1200,900 --autocenter --viewall assembly.scad
```

### Manual checks (not wired into `validate_scad.sh`)

Run these when their trigger applies — they need inputs the normal per-part render
does not produce:

- **`scad-check check-printability`** — FDM overhang and wall thickness. **Not a gate**:
  measured 2026-09-12 it FAILED 4 of 4 real parts, for two different reasons. Any
  FDM part with a fillet or a hole has *some* face past 45°, so overhang area alone
  does not separate good from bad; and the thin-wall reading is corrupted on a mesh
  with sub-micron edges (a real part reported a "0.014 mm wall" -- see
  `scad-check check-connectivity`'s DEGENERATE GEOMETRY note, which is where to look first).
  Run it by hand with `--stl` once the mesh is clean.
  Rules come from versioned `scad-modeler/profiles/manufacturing.toml` profiles (`fdm_generic`, `sla_generic`, `sls_generic`); select one with `--profile`, or pass a same-schema file with `--profile-file`.
  `--process` selects the matching generic profile, explicit thresholds such as `--layer`, `--min-wall`, and `--inplace-gap` override profile values, and output records the selected profile ID and version.
- **Load / strength** — not checked at all; needs a datasheet and material properties
  this chain cannot derive from geometry.

### Declarations

Declare expectations in the `.scad` file next to the part's own dimension variables.
`EXPECTED_BBOX` and `EXPECTED_THROUGH_HOLES` are **required** on every printable part
(`CHECK_RESULT declarations`): without them a 62 % thinner gear passed every check
(audit, 2026-11-01). Where one truly cannot apply, write the reason instead:
`// NO_BBOX: <why>` / `// NO_THROUGH_HOLES_CHECK: <why>` (an empty reason counts as missing).

**Approved numbers (P5).** Before writing geometry for a multi-part project, put the size
and through-hole count the user agreed to in `acceptance.json` at the project root:
`{"parts": {"plate": {"bbox": [40, 20, 5], "through_holes": 2}}}`. Show it to the user;
after their yes run `$S/scad-check acceptance approve --quote "<their exact words>"` (writes
`acceptance.lock`), then `$S/scad-check acceptance emit` prints the declaration lines to paste.
`CHECK_RESULT acceptance` fails when the spec changed after approval or a part declares
other numbers, so a failing part is fixed in the geometry, never in its comment. The stop
gate blocks if the quote is not in one of the user's messages: you cannot approve your own
numbers. If the user wants different numbers, they change acceptance.json and approve again.

```openscad
// EXPECTED_BBOX: [40, 20, 15]
// EXPECTED_HOLE: [0, 0, 5, "Z", 8.0]   // axis point, axis, target across-flats Ø
// EXPECTED_BODIES: 2                    // only if genuinely multi-shell
// EXPECTED_THROUGH_HOLES: 2             // topological through-holes (scad-check check-topology)
// SENSITIVE_TO: wall                    // re-render with wall x1.5; unchanged = hard-coded (scad-check check-sensitivity)
// PREVIEW_FILE: renders the 2U and the 1U post 12mm apart for comparison
```

`PREVIEW_FILE` marks a `parts/` file that renders several variants side by
side, not one printable part — without it, connectivity and bbox FAIL on every run
and a real FAIL stops being read. It must **not** be used to silence a file that
renders two genuinely different printable parts. A file defining `module`(s) and
instantiating none is recognised automatically as a shared library. Full rules:
`references/validation.md`.

Assembly-level declarations: `joints.json` (contacts + `motion`), `bores.json`,
`attachments.json`, `fusions.json`. **Templates for all four are in `templates/`** —
copy to the project root. A missing one is SKIP naming that template, not a pass;
without `joints.json` the static collision check still runs and prints a paste-ready
stub.

Exit codes differ per script, so check the one you are calling: the individual
checkers use `0` pass · `2` **degraded — treat as not checked, not as pass** · `3`
fail · `4` usage error (see the table in `references/validation.md`, and
`scad-check check-intake` is the odd one: `2` means no manifest at all). **`validate_scad.sh` itself
returns `0` (all executed checks passed), `1` (a check failed), `2` (`NOT VERIFIED`: a check was inconclusive) or `5` (the env gate failed)** (`CHECK_RESULT env=FAIL`, nothing
else ran) — it is a bundle, so read its `CHECK_RESULT` and `COVERAGE` lines rather than
its exit code.

**Read the COVERAGE line, not just the exit code.** Every run ends with
`COVERAGE: N passed, N failed, N not-applicable, N inconclusive, N advisory.`

**Five outcomes, not two**, and the distinctions are load-bearing:

| Outcome | Means | Next action |
|---|---|---|
| `PASS` / `FAIL` | ran, answer is known | FAIL: fix the model |
| `not-applicable` | does not apply here (a declaration is absent) | add the declaration if it should apply |
| `inconclusive` | **ran and could not determine an answer** | fix the checker or its inputs, never read as success |
| `advisory` | ran, reports, does not gate | read it and judge |

A `SKIP` is not a pass. `INCONCLUSIVE` is the one outcome that must never be
read as success: it is the difference between "I looked and it is fine" and
"I could not look". SARIF separates `notApplicable` from `open`, TTCN-3 makes
`inconc` and `none` first-class verdicts, and pytest exits 6 rather than 0 when
nothing was collected: the same three-way split. Measured 2026-09-12 on 11 real
projects, 7-11 of 18 checks were not-applicable because the declarations did not
exist yet.
1. **Fix any failure at the source** (wrong parameter, wrong layout position) — do not
   loosen an `assert()`, a tolerance, or a collision threshold to make it go away.
2. **After any geometry fix, re-run the whole cycle, not just the check you were
   fixing.** A fix for one failure can silently break something that was previously
   fine and that nothing was watching — that is exactly how the connectivity bug was
   born: a leg radius was widened until `scad-check check-collisions` said OK, and the session
   stopped there instead of re-running `validate_scad.sh --all`, which would have
   caught the new disconnection immediately. Stopping at the first green result for the
   thing you were looking at is not the same as the part being right.

**Full detail — reasoning history, exact declaration semantics, tolerance derivations,
edge cases, dependency installs: `references/validation.md`.** Read it when a gate
fails or when declaring anything beyond the three comment forms above.

## 8. Final report

**Before writing it, run `scad-check check-rules --project-dir .`
and cite its FULL output** (not a paraphrase) in the report, including its
list of MANUAL rules and your own explicit done/skipped/not-applicable
self-assessment for each one. This is the L3/L4 self-check loop from
`references/rules_enforcement.md`: rule-following that depends on being
remembered mid-conversation drifts under context load; a gate that has to
be run and quoted does not. A report that says "all checks passed" without
this citation is not distinguishable from one where a step was silently
skipped, which is the exact failure mode this exists to close.

After every check passes, report:
- Files created/changed.
- BOM: split **Printed** (material, print orientation, quantity) from
  **Purchased** (NopSCADlib vitamin or supplier part number, quantity) —
  see `references/hardware.md`. A print orientation on a bearing is a sign
  something was missed, not a style choice.
- Critical dimensions carried over from the calculation table (ratios, center
  distances, bearing fits) — these are what the user needs to double check against
  their own understanding of the mechanism.
- Any remaining `PATIKRINTI` items that couldn't be resolved.
- Suggested print orientation per part.

If a check failed during this session and you fixed it — not a routine
addition, an actual bug (a wrong test, a hang, a false pass, an inaccurate
claim caught by cross-checking) — register an entry in `../INCIDENTS.json` before
finishing via `scad-check incidents add --title ... --where ... --symptom ... --root-cause ... --fix ...`.
This is raw data for a later pattern-review pass, not something to analyze now; just log it accurately.

## Reference files

- `references/examples.md` — **what to copy, and from where.** A working 102-line
  project that validates clean (18 checks, 11 pass), the six patterns in
  `patterns.scad` and when each applies, and how to mine sibling projects.
  Read it **before writing geometry**, not after: the file layout, the `at()` pattern
  and the MODE switch are cheaper to copy than to reconstruct from the prose here.
- `../references/retrieval.md` — routing table: which skill to load, passport format, abstention rule.

- `references/validation.md` — **full detail behind §7**: every gate's reasoning,
  exact `joints.json`/`bores.json` field semantics (`expected_bounds`,
  `forbidden_regions`, `derivation`, `multi_region_ok`, `joint_type`), tolerance
  derivations, exit-code meanings, edge cases, dependency installs. Read it when a
  gate fails or when declaring anything beyond the three comment forms in §7.
- `references/validation_decision_tree.md` — Mermaid flowchart: "which check
  applies to my situation right now", across ~10 scripts with different
  triggers (mandatory/opt-in/manual). Navigation aid only, not authoritative
  — `references/validation.md` (with its incident citations) wins if this drifts.
- `references/intake_and_analysis.md` — Stage 0/0.5: requirements JSON
  schema (confirmed/estimated/unknown status discipline), printed-vs-purchased
  decision criteria (NopSCADlib vitamins), similar-variant retrieval over past
  designs (direct read-through of past READMEs, not an embedding index — the
  archive is ~12 projects, too small for vector search to earn its cost).
- `references/mechanics_and_motion_planning.md` — motion taxonomy
  (rotation/translation/rolling/flexure), FDM fit-clearance tables,
  `design_manifest.json` motion block that auto-triggers the mechanics checks.
- `references/change_propagation.md` + `scad-check check-dependencies` — the
  "choice tree": param→part dependency DAG; on any edit, dirty-root from the
  changed variable and recompute only the affected chain in topological order,
  escalating to the full `--all` re-run on any parse uncertainty. Since
  2026-08-21, `--change VAR --joints joints.json --bores bores.json` also
  reports which *declared* contacts/motion/bores are affected, not just
  which part files — a file being affected doesn't by itself say a declared
  requirement on it needs re-checking (real gap, INCIDENTS.json 2026-08-21).
  Also since 2026-08-21: every `--change` prints an **edit class** (C1-C5,
  weakest to strongest downstream reach — C1 nothing tracked reached, C2 a
  part file only, C3 a declared bore, C4 a declared cross-part contact, C5 a
  declared motion driver) naming the *minimum* re-validation the edit
  actually needs, e.g. C2 → just that part's local geometry checks, C5 →
  full `validate_scad.sh --all` since a motion/ratio change invalidates both
  the static collision precondition and the sweep. Advisory scoping the
  model reads and acts on, same fallback discipline as the requirement
  cross-reference above — no automated skip mechanism, and the full
  `--all` re-run remains the safe default whenever the classification
  itself might be incomplete (e.g. an unparsed construct).
- `scad-check check-margin-provenance` — added 2026-08-22 (§2, R-15,
  INCIDENTS.json Phase-2 Pattern 1): flags a params.scad assert() whose
  formula omits a clearance term the real geometry applies to one of the
  assert's own dependencies. Heuristic (textual adjacency, not real
  data-flow analysis) — escalate to a human/agent read when it fires.
  A second mode (added 2026-09-04, INCIDENTS.json `nas_deck_v3`) flags a
  geometry-consumed local variable with no assert of its own where a
  same-family sibling variable is asserted instead — the "wrong variable
  checked" shape, distinct from "right variable, incomplete formula."
  Runs across `--scad` and every file under `--parts-dir`.
- `tests/` — added 2026-08-22: a persisted regression suite for this
  skill's OWN checker scripts (`bash tests/run_all.sh`), not for a user's
  project. Each `fixtures/<name>/` is usually a direct reproduction of a
  real `INCIDENTS.json` incident, committed instead of built-and-discarded
  in a scratch directory each time. See `tests/README.md` for the
  convention when adding a new one.
- `scad-check check-printability` — added 2026-08-22 (§7, R-17): FDM
  overhang (face-normal vs. build axis) and wall-thickness (ray-cast)
  checks, grounded in independently-researched precedent, not this
  project's own design. Standalone, not auto-wired — see its docstring
  for a confirmed wall-thickness edge-case limitation near sharp features.
- `scad-check check-param-context` — added 2026-08-22 (§2, R-16,
  INCIDENTS.json Phase-2 Pattern 3): opt-in via `use_param()` declarations;
  finds a params.scad value shared across ≥2 hardware-fit contexts where
  one context's constraint was never verified by its own file's assert().
- `scad-check validation-log` — added 2026-08-21: every `validate_scad.sh`
  CHECK_RESULT and every standalone run of `scad-check check-collisions`,
  `scad-check motion-sweep`, `scad-check check-bore-reachability`,
  `scad-check check-subfeature-overlap`, `scad-check check-dependencies`, `scad-check check-rules`
  appends one JSON line (timestamp, project, checker, exit code, command,
  short summary) to `$SCAD_MODELER_LOG_DIR/validation_log.jsonl` (default
  `~/.claude/scad_modeler/validation_log/` if that env var is unset).
  Best-effort and silent on failure — never affects a check's own exit
  code. Motivation: reconstructing a real project's validation history
  after the fact (from `calculations.md` prose alone) lost almost every
  exact command, exit code, and timestamp when tried directly — confirmed
  against a ~26-round real history, 2026-08-21. This is raw material for a
  later pattern-review pass, same purpose as `INCIDENTS.json`, just captured
  live instead of written up afterward — it does not make anything
  "learn" automatically; nothing currently reads this file back in.
- `references/rules_enforcement.md` — why agents drift from written rules and
  the layered countermeasure (prompt reminders → deterministic gates →
  self-verification loop → machine-checkable rules manifest). §5 (added
  2026-08-22) names a recurring gap shape found across several same-day
  fixes: a check/reference that correctly REPORTS a fact but never
  PROPOSES the action that fact implies — apply this lens when designing
  any new check, not just when auditing past ones.
- `rules_manifest.yaml` + `scad-check check-rules` — L4: the single list of
  every rule in this skill, with a detector for whether it applies to the
  current project and, for rules with an automated gate, the exact command
  that proves it (not a description a model could paraphrase incorrectly).
  Rules with no automated gate (whether the §0.6 narrative was actually
  written, for example) print as MANUAL rather than being silently skipped —
  §8 requires citing this script's full output, including a stated verdict
  for every MANUAL rule. Needs `pyyaml`.
- `scad-check check-intake` — Stage 0 gate: validates
  `design_manifest.json`/`requirements.json` against the OpenSCADDesignSpec
  schema in `intake_and_analysis.md`, and fails on any parameter still
  `status: "unknown"` (an `estimated` value is fine and only reported —
  `unknown` means a question intake asked was never answered, which the
  same reference file calls the single biggest source of wrong designs).
  Needs `jsonschema`.
- `../INCIDENTS.json` — append-only log of real bugs found and fixed (§8). Not
  reviewed automatically; a later pass reads it for patterns worth promoting
  into a permanent rule here.
- `references/hardware.md` — §4.5: positioning purchased hardware
  (NopSCADlib "vitamins" -- bearings, motors, screws) as real, checkable
  geometry instead of an invisible cavity-only assumption. Confirmed
  end-to-end against `scad-check check-collisions` with no changes to the checker.
- `references/planning.md` — §0.5's full workflow: a 6-field decisions log
  (including the `Criticality` column `scad-check check-assumptions` enforces), a
  lightweight Pugh comparison for competing architectures, and a minimal
  dependency matrix for part ordering. Grounded in real design-process
  literature (Pahl & Beitz, DSM, Pugh) with citation caveats spelled out.
- `templates/plan.md` — copy to `plan.md` per project; the artifact
  `scad-check check-plan` enforces. Ships deliberately unfillable-by-accident (the
  raw template fails the check) — tested against 5 synthetic cases plus a
  real `validate_scad.sh` integration run before being wired in.
- `scad-check check-plan` — fails if §0.5 Planning didn't actually happen:
  fewer than 2 architecture options with no declared exemption, no
  confirmed `Decision` row, or a `layout.scad` part missing from the plan's
  parts table (a part invented later, during detailing, that skipped
  planning entirely — the most valuable of the three, and the exact gap
  that let the rear_axle incident happen). Opt-in: skips if no `plan.md`.
- `scad-check check-assumptions` — fails validation if a `Critical` row in
  the decisions log is still unresolved. Targets the single most
  evidence-backed root cause of real mechanical failures found in a
  2026-08-19 research pass (wrong/unverified design assumptions), which no
  geometry check can see. Opt-in: skips silently if `calculations.md` has no
  decisions-log table.
- `scad-check check-service-envelope` — fails if a `service_envelope.md`
  (`templates/service_envelope.md`) exists with a blank field. Targets the
  second most evidence-backed root cause (service-load/environment
  mismatch — vibration, thermal, wear, duty cycle). Opt-in: skips if the
  file doesn't exist.
- `scripts/validate_scad.sh` — render/validate every part + assembly, auto-discovers
  files under `parts/` (no manual list to keep in sync); also runs the bounding-box
  check below for any part that opts in.
- `scad-check check-connectivity` — confirms a part's rendered STL is a single
  connected body (default, no declaration needed) via the Rust mesh engine's connected-
  body count; a bbox and a between-STL collision check both miss a part that
  silently split into two disconnected islands. `// EXPECTED_BODIES: N` opts
  out for the rare genuinely-multi-body part. No separate runtime setup is needed.
- `scad-check check-dimensions` — compares a rendered STL's bounding box against
  a part's declared `// EXPECTED_BBOX: [x, y, z]`, with the tolerance derived
  from `$fn`/`$fa`/`$fs`. It measures bounds directly and does not require the
  boolean operations used by `scad-check check-collisions`.
- `scad-check check-plan` — the planning gate: refuses detail work while the
  architecture is unchosen, a blocking assumption stands, or a layout part never
  went through the plan. Exit 0/1/4.
- `scad-check motion-sweep` — interference and clearance through a declared
  motion cycle, with gear-tooth periodicity and adaptive refinement around the
  tightest position. Exit 0/2/3/4 like the others; `--json` for a machine-readable
  result.
- `cargo test --workspace --locked` — end-to-end acceptance test: builds a part whose
  answers are known in advance, runs the whole chain, and checks each tool
  reaches the right verdict — including that the bore check *fails* on an
  uncompensated bore. Run it once per machine before trusting the toolchain.
- `scad-check env-gate` — detects OpenSCAD, libraries (by entry-point file, not by
  folder name), legacy implementation dependencies and any calibration profile; reports the
  highest confidence tier the environment supports. Run it before trusting
  anything environmental. Exit 0 ok / 2 degraded / 3 no OpenSCAD.
- `scad-check check-features` — measures declared bores flat-to-flat by
  sectioning the mesh, catching the undersizing a bbox check cannot see. The
  required mesh operations are included in the Rust CLI.
- `native Rust tessellation logic` — OpenSCAD's facet-count formula plus the
  inscribed-polygon error bounds, and the `$fn`/`$fa`/`$fs` parser that follows
  one level of `include`. Imported by `scad-check check-dimensions`; read its header for
  why across-flats deficit and bbox deviation are different quantities.
- `scad-check check-collisions` — Rust mesh interference **and clearance**
  check between already-positioned part STLs, with declared intentional
  contacts. The Rust build includes the boolean engine used to measure a
  declared press fit against its range.
- `templates/plan.md` — the four planning gates, in the shape `scad-check check-plan`
  reads.
- `references/planning.md` — why concept precedes detail, minimal Pugh and
  dependency-matrix formats, and what the literature actually supports.
- `templates/joints.json` — starting point for declaring intentional contact
  pairs.
- `scad-check check-bore-reachability` — §0.6/§7: point-containment scan along
  a declared bore axis, catching a bore that's the right diameter at its seat
  but sealed behind unbored material somewhere between the seat and the
  outside — the exact failure `is_watertight`/`scad-check check-connectivity`/
  `scad-check check-features` all report clean on, since a sealed cavity is still one
  valid watertight shell. Opt-in via a project-root `bores.json`; auto-runs in
  `validate_scad.sh --all` once that file exists. The required mesh operations
  are included in the Rust CLI.
- `scad-check check-subfeature-overlap` — §0.6/§7: boolean-intersection
  overlap check between named sub-modules of the *same* part, exported solo
  before `union()` — the gap `scad-check check-collisions` structurally can't close,
  since two overlapping solids `union()`-ed into one part are still one
  valid, watertight, single-body shell with no trace of the overlap. Declared
  exemptions via `--exempt fusions.json`. Wired into `validate_scad.sh` (the solo sub-feature export is an extra step the part
  author adds). Uses the boolean engine included in the Rust build for volume measurement.
- `../openscad-cad/references/confidence-tiers.md` — what may be claimed at each
  tier, the gates each requires, and the default table that keeps the spec a
  contract rather than an interrogation. State the tier reached in the final
  report (§8).
- `templates/part_template.scad` — starting point for a new part file, includes
  the `EXPECTED_BBOX` convention.
- `templates/layout.scad` — starting point for a new assembly's `layout.scad`.


<!-- Verbatim original SKILL.md body retained during the short-router split. -->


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
| Fasteners (every screw) | `fasteners.json` (assembly coords: head seat, axis, length, `into`; optional `nut_standard`: `DIN 934` default or `ISO 4032`) | `scad-check check-fasteners` (gate `fasteners`: head room, shank, pilot, bite, crossings; sourced Bossard nut and ISO 4762 key dimensions from `components/fasteners.toml`; an unlisted nut size warns and assumes `1.8*d`; ISO 4762 M24 is absent and needs `tool_d_mm`) |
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

Thermal cases in `fea.json` use `"type": "thermal"`, `t_initial_c`, `t_final_c`, and either
`alpha_per_k` or the three `alpha_1_per_k`, `alpha_2_per_k`, `alpha_3_per_k` values. They run through
CalculiX; the internal solver returns INCONCLUSIVE. Only a uniform temperature field is supported.
An optional `gap` object reports the initial and final mean separation between node selectors: `{ "a": {"box": [[...],[...]], "tol": 0.01 }, "b": {"box": [[...],[...]], "tol": 0.01 }, "axis": "x", "min_mm": 1.9, "max_mm": 2.1 }`. Selectors use the support `box`/`tol` form; the gap is mean selected `b` coordinate minus mean selected `a` coordinate, including displacement at the final temperature. Either bound may be omitted. Empty selectors are usage errors; gap limits are judged only when the displacement mesh sequence converges.
Steady radial gradients and multi-material thermal assemblies are not implemented. For printed PLA,
provide `tg_c`; a requested initial or final temperature within 5 K of Tg is INCONCLUSIVE because
linear CTE no longer represents the irreversible shrinkage near/above Tg.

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
