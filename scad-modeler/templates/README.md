<!-- RAG-passport: file=templates/README.md | skill=scad-modeler | applies_to=[templates, copy-into-project, joints, layout, part, plan, service-envelope] | version=2026-09-11 | source=06_RAG_taisykles (T2). Carries applies_to for the JSON template, which cannot hold a comment. -->
# Templates — what to copy, and when

Every file here is a **template to copy into a project**, not to edit in place.

**`validate_scad.sh` runs from the PROJECT ROOT** -- the directory that contains
`parts/`, `assembly.scad` and the JSON declarations. Copy these files there, not
into a `scad/` subdirectory: the gate globs `parts/*.scad` relative to the current
directory, so a project laid out one level down gets "no files found under
parts/*.scad" and used to report a green run with nothing checked. It now fails
loudly instead, and names the `scad/parts/` case if it sees it.
The JSON one carries no comment header (JSON has no comments), so its passport
lives here.

| Template | Copy to | Use when | Passport |
|---|---|---|---|
| `plan.md` | project root `plan.md` | Any assembly with 3+ parts or genuinely uncertain architecture. Gate: `scad-check check-plan` — fails without 2+ architecture options and a confirmed `Decision` row. | `applies_to=[plan, architecture-options, decision]` |
| `layout.scad` | project root (next to `parts/`) | Every multi-part assembly. Holds each part's position in assembly coordinates via `at()`. | `applies_to=[layout, positions, assembly-coordinates]` `units=mm` |
| `assembly.scad` | project root (next to `parts/`) | Every multi-part assembly. Carries the guarded `MODE`/`PART` switch that `validate_scad.sh` drives with `-D` to render each part positioned. Without the `is_undef` guard the `-D` is silently overridden and every "part" is the whole assembly — measured on `server_rack_modular_v4`: 136 meaningless collision reports from 17 copies. | `applies_to=[assembly, MODE-switch, PART-dispatch, positioned-parts]` |
| `part_template.scad` | `parts/<part>.scad` | Every printed part. Local coordinates, ends in an unconditional top-level call (what makes it render standalone — and why `assembly.scad` must `use` it, never `include` it). | `applies_to=[part-file, local-coordinates, EXPECTED_BBOX, EXPECTED_HOLE, trailing-call]` |
| `joints.json` | project root `joints.json` | Declared contacts between separately-exported parts (press fits, snap fits, gear meshes), plus the `motion` block for anything that moves. Consumed by `scad-check check-collisions` and `scad-check motion-sweep`. | `applies_to=[declared-contact, press-fit, gear-mesh, motion, derivation, expected_bounds]` |
| `behavior.json` | project root `behavior.json` | Every body (printed parts and purchased vitamins), what holds it (`joints`, `max_gap` ≤ 1 mm), the pose grid, clearances and the ground. Joint `type`/`at`/`axis`, `dof` and ball `angle` limits feed the P24 kinematics block. Consumed by `scad-check check-behavior` (P23, P24). | `applies_to=[assembly-behaviour, holds, moves, stands]` |
| `loads.json` | project root `loads.json` | Static load cases (support, load point, force, print direction, material) for printed beams. Consumed by `scad-check check-strength` (P24, gate `strength`). | `applies_to=[strength, loads]` |
| `dynamics.json` | project root `dynamics.json` | Modal, rigid-body and actuator declarations. Modal `excitations` couple a declared scenario to motor speed; each requires an RPM or Hz value, optional positive integer orders (default 1), separation in `(0,1)`, and a project supplied reason. The scaffold's nulls and angle-bracket text must be replaced with project data. | `applies_to=[dynamics, modal, scenario-excitation]` |
| `fusions.json` | project root `fusions.json` | Sub-features that are MEANT to overlap inside one part's `union()` (a boss blending into its tower). Passed to `scad-check check-subfeature-overlap` with `--exempt` when present. | `applies_to=[intentional-fusion, subfeature-overlap, exempt]` |
| `bores.json` | project root `bores.json` | Any part with a hole that must be open along its whole path (bearing, shaft, fastener). Gate: `scad-check check-bore-reachability` — a sealed bore is one connected watertight shell and passes every other check. No file = SKIP. | `applies_to=[bore, reachability, sealed-bore, axis-segment]` `units=mm` |
| `attachments.json` | project root `attachments.json` | Any part fastened to another. Gate: `scad-check check-attachment` — a bare panel with no bosses passes connectivity and dimensions while being impossible to fasten. No file = SKIP. | `applies_to=[attachment, fastening, boss, min-material]` `units=mm` |
| `stackup.json` | project root `stackup.json` | One-dimensional tolerance chains. Worst-case and RSS remain available; Monte Carlo chains require a fixed seed, scrap limit, and declared per-link distributions with sources for normal and empirical data. | `applies_to=[tolerance-stack, worst-case, RSS, Monte-Carlo, scrap-rate]` `units=mm` |
| `service_envelope.md` | project root `service_envelope.md` | Parts that need maintenance access, cable routing, or air flow. Gate: `scad-check check-service-envelope` — fails on a blank field. | `applies_to=[service-envelope, maintenance-access]` |

## Field semantics

The full field set for `joints.json` (`expected_interference_mm`, `derivation`,
`expected_bounds`, `forbidden_regions`, `multi_region_ok`, `joint_type`) is
documented in `../references/validation.md`. `derivation` is **required** whenever
`expected_interference_mm` is declared — a hand-typed range with no stated origin
is how a wrong declaration goes unnoticed.

**Every declaration above is the difference between a check that runs and a check
that reports SKIP.** Measured across 11 real projects on 2026-09-12: `attachment`,
`bore_reachability` and `intake` were SKIP in **all 11**, because no project
had the file. The checkers were written and tested; nothing ever fed them.
