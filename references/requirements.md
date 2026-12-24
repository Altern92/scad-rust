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

Check-wide per-part requirements need a PASS record for every applicable part. A `NO_BBOX` declaration opts a part
out of dimensions; parts without `EXPECTED_HOLE` are not feature subjects. Feature record IDs such as
`features peg.stl …` are attributed to part `peg`. Use `select.part` to scope one requirement to one resolved part.
Sensitivity effect selectors include `effect.parameter` and `effect.part`; the selected part also scopes the subject,
and exactly one corresponding MEASURED PASS record must provide both the measured delta and its uncertainty.
Coverage reports the number of subjects with PASS evidence. `topology`, `proportions`, `silhouette`, and
`bore_reachability` and `printability` emit no per-part records in `validate --all`, so their check-line status is
their single whole-check subject. Fasteners records are per fastener rather than per part, so that check also uses
the whole-check status. The current printability line is ADVISORY and cannot satisfy a PASS requirement.

Each requirement also includes its check's `CHECK_RESULT` status, even when the check emitted more detailed records;
the worst verdict wins. Named subcheck records are attributed to their parent check. A measured PASS whose uncertainty
interval crosses its declared limit is downgraded to INCONCLUSIVE. Receipts hash project SCAD inputs and their
include/import/surface closures, resolved SCAD library files, JSON and Markdown declarations, lock files and rendered
STLs; changing one makes coverage NOT CHECKED until validation runs again.

The release gate also blocks on failed or inconclusive `limits`, `env`, `declarations`, and `receipt` checks, even
when a profile omits those checks. A FAIL or INCONCLUSIVE record not selected by any requirement in the specification blocks release,
even when the active profile omits its requirement. The same applies to FAIL or INCONCLUSIVE check statuses when a check wrote no record;
SKIP, SKIPPED and ADVISORY statuses do not block. To accept an inconclusive check deliberately, select it with a requirement and add an
applicable waiver in `waivers.json`; after human approval, the gate can complete. A receipt material table hash is checked against the current
checker table when the record names a file under the skill root. Validation receipts produced with user `--define`
values cannot support coverage.
Human approval is profile-specific and bound to the source/declaration snapshot as well as the spec, geometry and
checker build; existing `requirements.lock` approvals without those bindings are VOID and must be renewed. Set
`SCAD_REQUIREMENTS_PROFILE` while approving (default `all`), and use a quote of at least eight characters.

`approval approve` and `approval status` also accept `--profile <name>`; it takes precedence over
`SCAD_REQUIREMENTS_PROFILE`. When the requirements file defines profiles, an unknown profile is a usage error.
The synthesized `validate <check>` record contributes to the requirement verdict but never to its minimum
evidence class. A successful `validate --all` receipt explicitly records `receipt=PASS` before signing.

Schema 2 requirements may use `select.feature` with an engineering-model feature ID. Feature selection is currently
supported only for the `features` check, whose records carry `feature_id`; fit records do not identify a particular
hole and cannot be selected this way. An unknown feature ID is a usage error, and a known feature without a matching
record is `UNVERIFIED`.
