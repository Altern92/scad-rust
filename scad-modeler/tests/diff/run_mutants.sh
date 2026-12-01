#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
. "$ROOT/scripts/resolve_python.sh"

usage() {
    echo "Usage: $0 --all --engine py | {checker|--all} --engine rust | --selftest" >&2
}

if [ "${1:-}" = "--selftest" ]; then
    exec "$SCAD_PY" "$ROOT/tests/tools/run_mutants_selftest.py" "$ROOT"
fi

if [ "$#" -ne 3 ] || [ "$2" != "--engine" ]; then
    usage
    exit 2
fi
engine="$3"
case "$engine" in
    py)
        if [ "$1" != "--all" ]; then usage; exit 2; fi
        export SCAD_ENGINE=py
        export SCAD_MODELER_SCRIPTS="$ROOT/scripts"
        echo "Python oracle: $SCAD_PY"
        echo "Running 34 stub mutation cases and their rejection checks"
        (cd "$ROOT/tests/fixtures/mutant_coverage" && bash run_test.sh)
        echo "Running 31 semantic mutation IDs"
        "$SCAD_PY" "$ROOT/tests/tools/semantic_mutants.py" \
            "$ROOT/scripts" "$ROOT/tests/fixtures" \
            "$ROOT/tests/semantic_mutants.tsv" \
            --legacy-dir "$ROOT/scripts/legacy"
        ;;
    rust)
        exec "$SCAD_PY" "$ROOT/tests/diff/rust_mutants.py" "$1"
        ;;
    *)
        usage
        exit 2
        ;;
esac
