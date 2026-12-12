# Feature identity and evolution policy

Geometric feature IDs are derived from the owning part, feature kind, and a key geometry rounded to
0.001 mm. `approval approve` records, for every requirement that selects a feature, the feature ID,
kind, owning part, quantized key geometry, and the 0.001 mm quantum in `requirements.lock`.

On later coverage and release-gate runs, the current model is compared with that locked fingerprint.
A requirement naming a feature is UNVERIFIED (exit 2) if the ID no longer identifies exactly one
feature, or if its kind, owner, or quantized geometry changed. FAIL evidence retains precedence over
feature evolution; a missing or changed feature never hides a FAIL.

| Change | Policy | Requirement result |
| --- | --- | --- |
| Preserved | Same ID and fingerprint resolve to one feature. | Ordinary record verdict. |
| Moved within the quantum | The quantized key is unchanged. | Preserved; ordinary record verdict. |
| Moved beyond the quantum | The locked ID no longer identifies that geometry. | UNVERIFIED, reason `moved`. |
| Split | More than one current feature has the locked kind and owner after the original key disappears. | UNVERIFIED, reason `split`; no child is selected. |
| Merged | Multiple locked features of the same kind and owner now correspond to one current feature. | UNVERIFIED, reason `merged`; no predecessor is selected. |
| Deleted | No current feature of the locked kind and owner remains. | UNVERIFIED, reason `deleted`. |
| Ambiguous | An ID has multiple current matches, or neighboring feature keys are within one quantum. | UNVERIFIED, reason `ambiguous`; no candidate is selected. |

The geometric ID is a lookup key, not proof that the same physical feature survived. Never resolve a
split, merge, or ambiguous boundary by choosing the first candidate. Re-rendering unchanged parameters
must preserve the fingerprint and verdict.
