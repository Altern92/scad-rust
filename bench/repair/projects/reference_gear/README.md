# Example: single-stage spur gear reduction

![Preview](preview.png)

An 11-tooth pinion driving a 66-tooth spur gear (6:1 reduction, module 1.0),
built with `scad-modeler` end to end: calculation table → centralized
params → per-part local coordinates → assembly layout → full validation
chain, including the part this skill is actually for — **verifying the
gears mesh correctly through a full rotation, not just in one static
pose**.

## Run it yourself

```bash
cd scad-modeler/examples/gear_reduction
scad-check validate --all
```

Each part renders as one connected body, both 5 mm bores measure correctly,
and the centre-distance check agrees with BOSL2 at 38.845 mm. The motion
sweep covers the full turn and finds 0.139 mm of minimum clearance across
202 sampled positions. Both parts declare their size and
through-holes, so `dimensions`, `topology` and `declarations` PASS. Exit code 0, ending in
`All executed checks passed (...)`.

Then, before treating it as done:

```bash
scad-check check-rules --project-dir .
```

## What this demonstrates

- **`params.scad`** — every dimension in one place, with `assert()`
  invariants (the reduction ratio, the shaft bore vs. the pinion's own
  pitch diameter).
- **Real gear teeth, not placeholder cylinders** — `parts/pinion.scad` and
  `parts/spur.scad` use BOSL2's `spur_gear()`, not hand-rolled involute
  math (SKILL.md §5 explains why: a from-scratch implementation failed
  silently on a degrees/radians unit bug that looked plausible in a
  render but was wrong by ~60x).
- **`layout.scad`** — positions both parts in one shared assembly
  coordinate system via `at()`. Also documents a real, non-obvious BOSL2
  gotcha found while building this example: `layout.scad` must itself
  `include <BOSL2/std.scad>` and `include <BOSL2/gears.scad>` even though
  it never calls a gear function directly, because BOSL2 redefines
  `translate()`/`rotate()` to track internal special variables that a
  gear module positioned through a plain (non-BOSL2-aware) `at()` can't
  otherwise see — read the comment at the top of the file for the full
  explanation.
- **`joints.json`** declares a module 1 gear mesh for the centre-distance
  check. BOSL2 applies a profile shift to the 11-tooth pinion. The example
  uses the resulting 38.8453 mm spacing and tooth phase from `params.scad`.
- **The full validation chain** — connectivity, bore measurement,
  declared-contact penetration depth, multi-region contact detection, and
  a full motion sweep, all wired into one `scad-check validate --all` call.

## What this deliberately skips

This is a 2-part, single-purpose gear pair with an obviously simple
architecture — exactly the case SKILL.md names as safe to skip §0.5
Planning and §0.6 Physical assembly narrative for. It also doesn't model
any purchased hardware (bearings, a real motor shaft) as NopSCADlib
vitamins — see `scad-modeler/references/hardware.md` for that, on a real
assembly where it matters.
