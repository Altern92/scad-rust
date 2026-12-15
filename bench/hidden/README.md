# Hidden planted-defect benchmark (AC-R30.3)

A second planted-defect set, written by a different model family (Antigravity `agy`) from the project format
only, without seeing `bench/` or the test fixtures. It lives outside the repository (by default
`$HIDDEN_BENCH_DIR`, on the owner's machine a directory on the SSD) and the coding agent is denied read access to
it by a Claude Code permission rule. A human reviews its `expected.json`.

```sh
python3 bench/hidden/run.py --bin "$CARGO_TARGET_DIR/release/scad-check" --record
```

The runner copies each case, runs `scad-modeler/scripts/validate_scad.sh --all` and prints counts only:
defects caught by the expected gate and exit code, flagged by another gate, missed; controls passed and false
alarms; errors. It never prints a case name, gate or validator output. `--record` writes the counts, the
`scad-check --version` string, the commit and the SHA-256 of `expected.json` to `bench/hidden/last-run.json`.

Release: commit `last-run.json` from a run with the release binary before tagging. `release.yml` runs
`run.py --check-release "$GITHUB_REF_NAME"` and makes no draft unless the recorded version matches the tag.
Failing cases go to the human or to the model that wrote them, not to the coding agent.
