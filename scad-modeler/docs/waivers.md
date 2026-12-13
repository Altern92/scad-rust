# Project waivers

An optional `<project>/waivers.json` file can waive a non-PASS requirement for a limited time:

```json
[
  {"id":"W-001","requirement":"REQ-1","reason":"Accepted residual risk","approver":"Jane Doe","expiry":"2027-06-30"}
]
```

Each entry must name a requirement from `scad_tests.json`, include a non-empty reason and approver, and use a real
`YYYY-MM-DD` expiry date. An unexpired waiver is reported as `WAIVED` and is recorded with the variant approval in
`requirements.lock`. It never overrides a `FAIL`; an expired waiver remains blocking and is reported with its id and
expiry date. `SCAD_CHECK_TODAY` can supply the comparison date for reproducible checks.
