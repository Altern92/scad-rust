# Uncertainty kinds in validation records

`uncertainty_kind` classifies the uncertainty attached to a record. It is optional so older 1.x records remain valid.

- `enclosure` identifies a deterministic interval that encloses the measured quantity. The checker must establish the bound; a sampling pitch alone is not an enclosure.
- `confidence_interval` identifies a statistical interval and includes `confidence`, such as `0.95`.
- `coverage_interval` identifies a measurement coverage interval and includes its `coverage_factor` (`k`).
- `model_form_unquantified` records model-form uncertainty that the checker has not bounded.
- `applicability_limit` records a known limit on where the method or model applies.

A confidence level or coverage factor describes the stated statistical or metrology model. It is not a guarantee about an individual part and does not imply zero probability of accepting a bad part. `INCONCLUSIVE` prevents a record from being treated as `PASS`; it does not quantify the probability of an incorrect decision.
