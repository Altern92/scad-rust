# Requirement traceability

`scad_tests.json` schema 1 remains valid with its existing fields and output. Schema 2 adds optional per-requirement
`parent`, `rationale`, `method`, and `status`. A parent names another requirement in the same file; parent chains must be
acyclic. The only supported status is `tbr`; it is shown in coverage and blocks release approval. Limits remain in the
locked engineering declarations, never in `scad_tests.json`.

`method` restricts which record evidence classes can satisfy a requirement:

| Method | Accepted record evidence classes |
|---|---|
| `test` | `MEASURED`, `SAMPLED` |
| `analysis` | `PROVEN`, `BOUNDED`, `ESTIMATED`, `SIMULATED` |
| `inspection` | `INSPECTION` |
| `demonstration` | `SAMPLED`, `SIMULATED` |

`INSPECTION` is a distinct Validation Record evidence class for direct inspection evidence. A record with another class
cannot satisfy an inspection requirement, even when its check and id match.

Check-wide per-part requirements need a PASS record for every applicable part. Use `select.part` to scope one
requirement to one resolved part. Coverage reports the number of subjects with PASS evidence. Sensitivity effect
selectors include `effect.parameter` and `effect.part`; exactly one corresponding MEASURED PASS record must provide
both the measured delta and its uncertainty.

Each requirement also includes its check's `CHECK_RESULT` status, even when the check emitted more detailed records;
the worst verdict wins. Named subcheck records are attributed to their parent check. A measured PASS whose uncertainty
interval crosses its declared limit is downgraded to INCONCLUSIVE. Receipts hash project SCAD inputs and their
include/import/surface closures, resolved SCAD library files, JSON and Markdown declarations, lock files and rendered
STLs; changing one makes coverage NOT CHECKED until validation runs again.

The release gate also blocks on failed or inconclusive `limits`, `env`, `declarations`, and `receipt` checks, even
when a profile omits those checks. Validation receipts produced with user `--define` values cannot support coverage.
Human approval is profile-specific and bound to the source/declaration snapshot as well as the spec, geometry and
checker build; set `SCAD_REQUIREMENTS_PROFILE` while approving (default `all`), and use a quote of at least eight
characters.

`approval approve` and `approval status` also accept `--profile <name>`; it takes precedence over
`SCAD_REQUIREMENTS_PROFILE`. When the requirements file defines profiles, an unknown profile is a usage error.
The synthesized `validate <check>` record contributes to the requirement verdict but never to its minimum
evidence class. A successful `validate --all` receipt explicitly records `receipt=PASS` before signing.
