# Release oracle d9bb7cc

This is the pinned Python source and environment for the first Rust release. The
original F0 receipt set continues to use its own `e42df09` snapshot.

Pass a local clone containing the full commit to the verifier. On the SSD
development host use the project launcher and the pinned mirror at
`$SCAD_DEV_ROOT/oracle/openscad-cad-skills.git`.

```bash
mirror=$SCAD_DEV_ROOT/oracle/openscad-cad-skills.git
bash contract/upstream/d9bb7cc/verify.sh "$mirror"
scratch=$(mktemp -d "${TMPDIR}d9bb7cc.XXXXXX")
git -C "$mirror" archive --format=tar "$(cat contract/upstream/d9bb7cc/commit.txt)" |
    tar -x -C "$scratch"
```

`archive.sha256` covers the entire Git tree, including fixtures. `source.tsv`
identifies the changed checker, receipt, integration, and CAD entry points.
`references/validation.md` and the fixture scripts give the project-local
declarations for `stackup.json`, `relations.json`, `metal_loads.json` and
the volume/mass markers. Full fixture, mutation and corpus receipts are F0-15.

## Reproduce the measurements

Start from a fresh checkout of the pinned tag for each recording. Fixture
scripts may modify their own scratch checkout during a run.

```bash
release=contract/upstream/d9bb7cc
mirror=$SCAD_DEV_ROOT/oracle/openscad-cad-skills.git
scratch=$(mktemp -d "${TMPDIR}d9bb7cc-measure.XXXXXX")
git clone --quiet --no-local --no-checkout "$mirror" "$scratch/source"
git -C "$scratch/source" switch --detach oracle-d9bb7cc

python3 tests/tools/generate_contract.py --baseline "$scratch/source" \
    --revision-file "$release/commit.txt"

# Keep a new run outside the tracked contract until its coverage is reviewed.
cp "$release/commit.txt" "$scratch/"
for command in exit-codes exit-map coverage; do
    python3 tests/diff/gen_contract.py "$command" --baseline "$scratch/source" \
        --revision-file "$scratch/commit.txt" || break
done

python3 tests/diff/capture_baseline.py --out "$scratch/receipts" --suite corpus \
    --oracle-contract "$release" --oracle-repo "$mirror"
bash tests/diff/run_diff.sh check_plan --oracle-contract "$release" --oracle-repo "$mirror"
```

`fixtures.tsv` enumerates the 165 original fixture scenarios. GenKit runs
separately. `stub_cases.tsv` and `semantic_cases.tsv` enumerate the 50 stub
cases and 175 semantic mutant IDs. The manifests describe coverage targets.
Record the actual fixture and mutant results for a baseline or for parity.
