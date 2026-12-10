#!/usr/bin/env bash
# H4 step 1: re-run each cargo-mutants survivor against tests cargo-mutants does not run
# (scad-check CLI tests, prop_inputs, metamorphic, and the checker's shell fixtures).
# Usage: CARGO_TARGET_DIR=<dir> bench/h4_rerun_missed.sh <mutants.out dir> <fixture glob> [nextest filterset]
# Default filterset: prop_inputs, metamorphic and every scad-check CLI test.
# Prints one line per mutant: KILLED <name> (by what) or SURVIVED <name>. Run in a throwaway worktree:
# each mutant's diff is applied to the tree and reverted with git checkout.
set -uo pipefail
out=$(cd "${1:?mutants.out directory}" && pwd)
glob=${2:?fixture glob, e.g. "motion_*"}
filter=${3:-binary(prop_inputs) | binary(metamorphic) | package(scad-check)}
root=$(cd "$(dirname "$0")/.." && pwd)
rust=$root/scad-modeler/rust
export SCAD_CHECK_BIN=${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR}/release/scad-check
export SCAD_MODELER_SCRIPTS=$root/scad-modeler/scripts
[ -z "$(git -C "$root" status --porcelain -- scad-modeler/rust/crates)" ] || { echo "crates/ not clean" >&2; exit 4; }
python3 - "$out/outcomes.json" > "$CARGO_TARGET_DIR/h4_missed.tsv" <<'PY'
import json, sys
for o in json.load(open(sys.argv[1]))["outcomes"]:
    if o.get("summary") == "MissedMutant":
        s = o["scenario"]["Mutant"]
        print(s["name"], o["diff_path"], sep="\t")
PY
# The gate must pass on the unmutated tree, or every mutant would look killed.
run_rust() { (cd "$rust" && cargo nextest run --release --no-fail-fast -p scad-check -p scad-checks -E "$filter" >/dev/null 2>&1); }
(cd "$rust" && cargo build -q --release -p scad-check) && run_rust || { echo "baseline rust tests fail on the unmutated tree" >&2; exit 4; }
for dir in "$root"/scad-modeler/tests/fixtures/$glob/; do
    (cd "$dir" && bash run_test.sh >/dev/null 2>&1) || { echo "baseline fixture $(basename "$dir") fails" >&2; exit 4; }
done
while IFS=$'\t' read -r name diff; do
    # cargo-mutants diffs name the mutation in the +++ header, so patch the file named by the mutant.
    (cd "$rust" && patch -s -p0 "${name%%:*}" < "$out/$diff") || { git -C "$rust" checkout -q -- crates; echo "NOAPPLY $name"; continue; }
    by=""
    if ! (cd "$rust" && cargo build -q --release -p scad-check 2>/dev/null); then by="build"; fi
    if [ -z "$by" ] && ! run_rust; then by="rust tests"; fi
    if [ -z "$by" ]; then
        for dir in "$root"/scad-modeler/tests/fixtures/$glob/; do
            (cd "$dir" && bash run_test.sh >/dev/null 2>&1) || { by="fixture $(basename "$dir")"; break; }
        done
    fi
    git -C "$rust" checkout -q -- crates
    if [ -n "$by" ]; then echo "KILLED $name ($by)"; else echo "SURVIVED $name"; fi
done < "$CARGO_TARGET_DIR/h4_missed.tsv"
