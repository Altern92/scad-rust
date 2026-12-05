---
disable-model-invocation: true
name: scad-modeler
description: 'Use for complex, multi-part parametric OpenSCAD mechanical assemblies — things with gears, bearings, reductions, multiple interacting printed parts, or where getting a dimension wrong means two parts collide or don''t mesh. Triggers on "gear ratio", "reduction", "bearing", "shaft", "assembly", "BOM", "center distance", "mechanical design", "RC car", "gearbox", "multi-part", "design a mechanism", "which architecture", "gearbox layout", or a brief vague enough that more than one mechanism would satisfy it — or requests to design several parts that must fit together and be validated. For a single simple part, use openscad-cad instead. Adds: gated planning before numbers, calculations before geometry, centralized positions, and dimensional/collision/motion validation. ALWAYS load openscad-cad alongside. ALWAYS query ../INCIDENTS.json (via scad-check incidents) before writing geometry.'
---

# SCAD Modeler — Multi-Part Mechanical Assemblies

Use this skill when two or more parts must fit or move together, or when the design
brief leaves the mechanism architecture uncertain. For one self-contained part,
use `openscad-cad`; for routing details, see `../references/retrieval.md`.

## One-part route

1. Read the project facts in `CLAUDE.md`, `AGENTS.md`, `README`, and design decisions.
2. Check relevant prior incidents with `scad-check incidents list` and `scad-check incidents search <term>`.
3. Follow `openscad-cad` to define dimensions and model the part.
4. Run `scad-check validate <part.scad>` and fix reported geometry issues.
5. Run `scad-check validate --all`.
   Then run `scad-check check-rules --project-dir .`; report both outputs.

## Reading budget

Open only the reference for the current decision:

- Uncertain architecture or 3+ parts: `references/planning.md`.
- Stage 0 facts and printed/purchased classification: `references/intake_and_analysis.md`.
- Fit, motion, or joint declarations: `references/mechanics_and_motion_planning.md` and `references/validation.md`.
- A failing gate or field meaning: `references/validation.md`.
- Copyable part/layout/assembly: `references/examples.md` and `examples/gear_reduction/`.
- Hardware, change impact, or rules: `references/hardware.md`, `references/change_propagation.md`, or `references/rules_enforcement.md`.
- Longer rationale and incident history: open only the matching section in `references/workflow_details.md`.

## Exit-code contract

General command contract: 0 = PASS, 2 = not checked, 3 = FAIL, 4 = usage,
5 = INCONCLUSIVE, and 1 = crash. `validate` retains its command-specific exit map;
check it with `scad-check list --exit-map`. A non-passing or unchecked result is never
success. Read `CHECK_RESULT` and coverage lines as well as the exit code.
`CHECK_RESULT env=FAIL` (exit 5) means the environment gate failed (OpenSCAD, a library or
the renderer is unusable): stop and fix the environment; no other result counts until it passes.
