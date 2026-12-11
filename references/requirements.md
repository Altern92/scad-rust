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

Schema 2 requirements may use `select.feature` with an engineering-model feature ID. Feature selection is currently
supported only for the `features` check, whose records carry `feature_id`; fit records do not identify a particular
hole and cannot be selected this way. An unknown feature ID is a usage error, and a known feature without a matching
record is `UNVERIFIED`.
