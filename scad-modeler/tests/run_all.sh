#!/usr/bin/env bash
# Persisted regression suite for scad-modeler's own checker scripts (added
# 2026-08-22). Every new checker built this project has, until now, been
# tested once against a synthetic fixture in a scratch directory that gets
# deleted right after the commit -- real, but throwaway, verification.
# Independent research (deep-research pass, 2026-08-22) explicitly flagged
# this as worth fixing: "deterministic regression fixtures ... run
# automatically ... to instantly catch any change that unexpectedly alters
# validation behavior." This is that: each fixtures/<name>/ directory is a
# self-contained, committed reproduction (usually of a REAL incident from
# INCIDENTS.md) with its own run_test.sh that renders whatever .scad it
# needs, runs the checker under test, and compares the exit code against
# what that fixture is supposed to prove.
#
# Usage: bash tests/run_all.sh
#        SCAD_FIXTURE_SHARD=k/n bash tests/run_all.sh   (run every n-th fixture from k; genkit in shard 0)
#        SCAD_FIXTURE_SKIP_SLOW=1 skips fixtures with a SLOW file (ci-fast; ci-full runs them)
#
# Not wired into validate_scad.sh -- this tests the SKILL's own scripts,
# not a user's project. Run it after changing any checker in scripts/.
set -uo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export SCAD_MODELER_SCRIPTS="$SCRIPT_DIR/../scripts"
SCAD_CHECK_BIN="${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-$SCRIPT_DIR/../rust/target}/release/scad-check}"
export SCAD_CHECK_BIN
# Fixtures call plain `openscad`; when the renderer is given only as $OPENSCAD (CI), expose it under that name.
if [ -n "${OPENSCAD:-}" ] && [ -x "$OPENSCAD" ]; then
    shim_dir=$(mktemp -d); ln -s "$OPENSCAD" "$shim_dir/openscad"; export PATH="$shim_dir:$PATH"
fi
gate_dir=$(mktemp -d)
"$SCAD_CHECK_BIN" env-gate --project-dir "$gate_dir"
gate_rc=$?
rmdir "$gate_dir"
[ "$gate_rc" -eq 0 ] || exit 5

pass=0
fail=0
failed_names=()
shard=${SCAD_FIXTURE_SHARD:-0/1}
shard_k=${shard%/*}; shard_n=${shard#*/}
case "$shard_k/$shard_n" in
    *[!0-9/]*|/*|*/) echo "SCAD_FIXTURE_SHARD must be k/n, got $shard" >&2; exit 4 ;;
esac
[ "$shard_n" -ge 1 ] && [ "$shard_k" -lt "$shard_n" ] || { echo "SCAD_FIXTURE_SHARD must be k/n with k < n, got $shard" >&2; exit 4; }
index=-1

for dir in "$SCRIPT_DIR"/fixtures/*/; do
    name="$(basename "$dir")"
    if [ ! -f "$dir/run_test.sh" ]; then
        continue
    fi
    index=$((index + 1))
    [ $((index % shard_n)) -eq "$shard_k" ] || continue
    if [ "${SCAD_FIXTURE_SKIP_SLOW:-0}" = 1 ] && [ -f "$dir/SLOW" ]; then
        echo "SKIP (slow, runs in ci-full): $name"
        continue
    fi
    echo "--- $name ---"
    if (cd "$dir" && bash run_test.sh); then
        echo "PASS: $name"
        pass=$((pass + 1))
    else
        echo "FAIL: $name"
        fail=$((fail + 1))
        failed_names+=("$name")
    fi
    echo ""
done

# GenKit suite (54 tests: 11 golden, 40 mutants, 1 assembly, 2 gate-mutants)
if [ "$shard_k" -eq 0 ] && [ -f "$SCRIPT_DIR/genkit/run_all.sh" ]; then
    echo "--- genkit ---"
    if SCAD_GATE="$SCAD_MODELER_SCRIPTS/validate_scad.sh" bash "$SCRIPT_DIR/genkit/run_all.sh"; then
        echo "PASS: genkit"
        pass=$((pass + 1))
    else
        echo "FAIL: genkit"
        fail=$((fail + 1))
        failed_names+=("genkit")
    fi
    echo ""
fi

echo "======================================"
echo "Regression suite: $pass passed, $fail failed."
if [ "$fail" -gt 0 ]; then
    echo "Failed: ${failed_names[*]}"
    exit 1
fi
exit 0
