<!-- RAG-passport: file=references/confidence-tiers.md | section=all | skill=openscad-cad+scad-modeler | applies_to=[tier-claim, validation-gate, abstention] | units=n/a | printer=FDM | version=2026-09-11 | source=06_RAG_taisykles (T2/T4) -->
# Confidence tiers — what may be promised, and on what evidence

State the tier in the final response, with the assumptions it rests on. The
point is not ceremony: it is that "here is your model" means something very
different at Tier 1 than at Tier 4, and saying which one applies is the
difference between a useful deliverable and an overclaim.

`scad-check env-gate` reports the highest tier the *environment* can
support. That is a ceiling, not a grade — a part only reaches a tier when its
gates have actually been run and passed.

**Never claim a tier whose gates did not run.** If a gate is unavailable, say so
and drop a tier. Dropping is normal; overclaiming is not recoverable, because the
user finds out by printing.

**How to know whether a gate ran** (added 2026-09-12): every check reports one of
five outcomes — `PASS`, `FAIL`, `not-applicable`, `inconclusive` (ran and could not
determine an answer) or `advisory` (ran, does not gate) — and the run ends with a
`COVERAGE:` line counting all five. **An `inconclusive` is not a gate that passed**, and
neither is a `not-applicable` you did not expect. Read the count before claiming a tier:
a run whose gates were mostly `not-applicable` has verified far less than the tier name
suggests. Detail: `scad-modeler/references/validation_decision_tree.md` · `validation.md`.

> Before 2026-09-12 this was unanswerable by inspection: ten of the eighteen checks
> emitted **nothing at all**, so „did not run“ was indistinguishable from „passed“ and from
> „does not exist“. A tier claim then rested on the model remembering what it had run.

---

## Tier 1 — Concept part

**Input:** a description, approximate size.
**Gates:** compiles; renders; geometry is non-empty; a human or model looked at
the render.
**May be said:** "this is the shape you described."
**May NOT be said:** anything about dimensions being correct, or about fit.

Looking at a render catches gross errors and nothing finer — see
`openscad-cad/SKILL.md` §1 on why visual inspection is a sanity layer rather
than a gate. Nothing numeric has been verified at this tier.

## Tier 2 — Envelope-verified part

**Input:** Tier 1 plus stated key dimensions.
**Gates:** Tier 1, plus `assert()`s in the model for the design invariants, plus
`scad-check check-dimensions` against a declared `EXPECTED_BBOX`.
**May be said:** "the outer envelope matches what you specified."
**May NOT be said:** that any hole, bore, or mating feature will fit.

A bounding box is nearly blind to inscribed-polygon undersizing, so it says
nothing about bores. This is the default tier for a bracket, an enclosure, or a
storage insert with generous clearances.

## Tier 3 — Fit-aware part

**Input:** Tier 2, plus fit intent per feature, print orientation, **and a
calibration profile for this printer and material**.
**Gates:** Tier 2, plus `scad-check check-features` on every fit-critical bore, plus
tessellation compensation applied (`true_hole_d()`, Pattern 0), plus the
measured process offset applied from the calibration profile.
**May be said:** "on the calibrated machine and material, this fit is expected
to work first try."
**May NOT be said:** the same about any other printer, material, or orientation.

**Why calibration is the hard gate here, not a nicety.** Measured on a Bambu Lab
X1-Carbon in PLA at 0.16 mm layers, features from 3–18 mm land at IT12–IT14,
with real intervals around ±0.08 mm at 3 mm and ±0.11 mm at 12 mm; every
external cylinder Ø10–50 mm came out 0.076–0.156 mm undersize. Those are the
same order as the clearance of a running fit. Tessellation compensation is
exact but two orders of magnitude smaller, so it cannot rescue an uncalibrated
fit. Without measured offsets, a fit claim is a guess with a number attached.
Source and caveats: `references/tolerances.md`.

## Tier 4 — Static assembly

**Input:** Tier 3 for each part, plus a shared coordinate system, plus declared
intentional contacts.
**Gates:** Tier 3 per part, plus `scad-check check-collisions` with a real
`--min-clearance` and an `--expected-contacts` file, on parts exported
positioned in assembly coordinates.
**May be said:** "in the assembled pose, nothing interferes and nothing is
closer than the stated clearance."
**May NOT be said:** that the mechanism works.

One static pose. A gearbox, hinge, latch or slider can be clear at 0° and
interfere at 37°.

## Tier 5 — Motion-verified assembly

**Input:** Tier 4, plus a `motion` block in `joints.json` declaring each moving
part's axis, origin and ratio, and the clearance the mechanism needs while
running.
**Gates:** Tier 4, plus `scad-check motion-sweep` passing across the declared range.
**May be said:** "at every sampled position of the declared motion, nothing
interferes and nothing is closer than the stated clearance."
**May NOT be said:** that the mechanism is proven clear.

The distinction in that last line is the whole tier. This is **sampling, not a
proof**: between two sampled positions nothing is checked. The adaptive pass
refines around the tightest configuration, which catches narrow clashes near a
minimum — in testing, a swinging arm's worst position was 354.5°, not the
obvious 0°, because its corner passes nearer than its flat end — but a clash
that is both narrow and far from the minimum can still slip between samples.
Quote the step size when claiming this tier, and say it was sampled.

Two more things gate honesty here rather than software: the ratios must be
right (meshing external gears turn opposite ways — a wrong sign sweeps a
mechanism that does not exist), and the declared range must actually cover the
motion the part will see in use.

## Digital validation and physical calibration

Report digital geometry and motion results alongside the calibration status
of the machine and material. A passing digital clearance or sweep establishes
the result for the evaluated geometry and tolerances.

The assembly sequence check tests straight translations at the declared pose.
Report the tested paths and poses. The analytical strength checks and optional
linear static FEA evaluate declared loads, boundary conditions, and material
properties under the applicable model assumptions. Report measured, skipped,
and inconclusive results. Physical fit, strength, and stiffness require
independent physical tests.

---

## Defaults, so this is a contract and not an interrogation

Do not block on a questionnaire. Infer these, **state every one you assumed in
the final response**, and let the user upgrade the tier by supplying real data.

| Field | Default | Basis | What breaks if wrong |
|---|---|---|---|
| Units | mm | OpenSCAD convention | everything |
| Process | FDM/FFF | scope of these skills | fit and tolerance expectations |
| Nozzle | 0.4 mm | common consumer default | minimum feature and wall rules |
| Layer height | 0.2 mm | common consumer default | Z accuracy, hole roundness |
| Material | PLA | common consumer default | shrinkage, strength, heat |
| `$fa` / `$fs` | 2 / 0.3 | keeps tessellation error ~µm | at OpenSCAD's own defaults a Ø8 hole is 0.23 mm undersize |
| Orientation | strength first, then supports | FDM is anisotropic | functional strength, Z accuracy |
| Calibration | none | assume uncalibrated | caps the part at Tier 2 |
| Fit intent | none stated ⇒ clearance, not press | safe direction | false collision reports |
| Motion | none ⇒ treated as static | safe direction | missed dynamic interference |
| Critical dims | outer envelope only | minimal safe default | internal fits go unchecked |

Two of these are worth overriding on sight rather than defaulting: `$fa`/`$fs`,
because OpenSCAD's stock values put a Ø8 hole 0.23 mm under nominal on their
own; and orientation, because on FDM it is a structural decision, not a
support-material convenience.

## Abstention rule (RAG T4 — precision over recall)

When the retrieved reference does not actually cover the case at hand (top
match is a weak/partial fit, units or printer profile differ, no fit intent
stated for a mating feature): **ask the user once instead of guessing.** A
wrong number presented confidently costs a print; a question costs a sentence.
Stop conditions: no calibration profile + fit claim requested → cap at Tier 2
and say so; conflicting references → cite both, pick neither silently.
Source: 06_RAG_taisykles (T4), cAST precision finding (R-002).

## Tier naming rule (mandatory in every final report)

State the tier the part actually reached, by name, in the final response — and
name the gates that ran to get there. This is not ceremony: it is the difference
between a deliverable and an overclaim, and the user has no other way to know
what was actually verified.

Shape of the sentence: *"Reached **Tier 3** — prints on the calibrated rig;
held back from Tier 4 because no positioned collision check ran."*

Three things this closes, all confirmed in real sessions:

1. **Running the gate bundle is not climbing the ladder.** A project ran
   \`validate_scad.sh --all\` 14 times and produced only 3 distinct gate
   signatures — the same bundle re-run, no new information, while the tier the
   design had actually reached was never named. If two consecutive runs give an
   identical failing signature, the next action must be a new hypothesis or a
   narrower probe — not another full run.
2. **A SKIP is not a PASS.** \`assumptions\` and \`mechanics\` report SKIP when a
   file is absent or no motion is declared. A report that lists SKIP gates
   without saying so reads as all-green. Say which gates skipped and why.
3. **A part that was designed as an enclosure while lacking closure, bracing or
   attachment must not be presented as that thing.** Name the shortfall in the
   report or fix it — silence is the failure mode.

**Cap the claim, not the design.** Saying "Tier 2" about a good part is normal
and cheap; overclaiming is not recoverable, because the user finds out by
printing.

Source: INCIDENTS.json 2026-09-10 ("tier ladder unused", rack_v6 session,
\`user_corrections.jsonl\` uc-007).
