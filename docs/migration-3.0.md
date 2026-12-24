# Moving from 2.x to 3.0

3.0 keeps the commands, input files and record schema of 2.1. What changes is when a check may say PASS. A project that
passed on 2.1 can now exit 2, 3 or 5 without any change to the model.

## Exit codes your scripts may test

| Command | Situation | 2.1 | 3.0 |
|---|---|---|---|
| `check-fits`, `check-assembly-sequence` | nothing was checked | 0 | 2 |
| `conformance` | FAIL | 1 | 3 |
| `conformance` | uncertainty zone | 2 | 5 |
| `check-strength` | spring without `max_shear_mpa`, snap without `max_strain` | 0 | 2 |
| `check-fasteners` | a fastener without a `drive_type` | 0 | 2 |
| `check-stackup` | Monte Carlo passes, the worst case does not fit | 0 | 5 |
| `motion-sweep` | combined motions: a clash between the old grid positions | 0 | 3 |
| `motion-sweep` | combined motions: a gap too small to prove | 0 | 5 |
| `release-gate` | an INCONCLUSIVE check that no requirement covers | 0 | blocked |

Exit codes mean the same in every row: 0 PASS, 2 not checked, 3 FAIL, 4 usage error, 5 inconclusive. `validate` keeps its
own codes (0 PASS, 1 FAIL, 2 inconclusive, 5 usage error).

## What to do for each

1. **Fits and assembly sequence.** Exit 2 means that no declared pair was checked. Declare the `fit`, or treat 2 as "not
   applicable" in your script if the project has none.
2. **Conformance.** Replace tests for exit 1 and 2 with 3 and 5.
3. **Springs and snaps.** Add `max_shear_mpa` or `max_strain` to the case in `loads.json`, from the material's data sheet.
4. **Fasteners.** Add `"drive_type": "hex_key"`, `"screwdriver"` or `"wrench"`, together with `head_d` and `head_h`. With a
   drive type but no head size the tool access is INCONCLUSIVE (exit 5). If a part that is put on later covers the head,
   list that part in the screw's `installed_before`, for example `["leg"]`; otherwise the tool counts as blocked (exit 3).
5. **Monte Carlo stackups.** Widen the limits, tighten the tolerances until the worst case fits, or use measured
   `samples_file` data for every link of the chain. For a one-off print use `method: worst`.
6. **A part moved by two or more motions.** For exit 5, read the pair and the place in the message, then widen the gap,
   narrow the ranges, or declare the contact in `joints.json` if the parts touch by design.
7. **Release gate.** Fix the named check, or select it with a requirement and add a waiver in `waivers.json`, which a
   person must approve.

## Also stricter, as bug fixes

These were wrong results in 2.1, so expect some new failures here too:

- Beam shear of T, I and other thin-web sections is computed from the section and can now FAIL where `1.5 V/A` passed.
- `scan-deviation` needs coverage of the nominal part; a one-sided scan is INCONCLUSIVE.
- `Motion` or `motion_cases` in `joints.json` is an error, not "nothing to sweep".

`CHANGELOG.md` has the full list.

## Approvals

Approvals made by 2.x are stale after the upgrade, because they are bound to the checker version. Run `validate` again, look
at what changed, then approve again.
