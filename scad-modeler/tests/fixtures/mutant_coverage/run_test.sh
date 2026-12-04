#!/usr/bin/env bash
# Rust CLI fixture coverage: each checker mapping must point to a present fixture.
# Runtime mutant injection is not available for the compiled Rust CLI.
set -euo pipefail
tests="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
table="$tests/mutants.tsv"
[ -x "${SCAD_CHECK_BIN:-}" ] || { echo "SCAD_CHECK_BIN must name the built scad-check executable" >&2; exit 1; }
[ -r "$table" ] || { echo "missing Rust checker fixture map: $table" >&2; exit 1; }
help=$("$SCAD_CHECK_BIN" --help)
while IFS=$'\t' read -r checker fixture pass_fixture; do
    case "$checker" in ''|\#*) continue ;; esac
    command=${checker//_/-}
    grep -Eq "^[[:space:]]+${command}([[:space:]]|$)" <<< "$help" \
        || { echo "AC-10: $checker has no scad-check subcommand" >&2; exit 1; }
    [ -f "$tests/fixtures/$fixture/run_test.sh" ] || { echo "AC-10: $checker -> $fixture: no such fixture" >&2; exit 1; }
    if [ -n "$pass_fixture" ]; then
        [ -f "$tests/fixtures/$pass_fixture/run_test.sh" ] || { echo "AC-7: $checker -> $pass_fixture: no such fixture" >&2; exit 1; }
    fi
done < "$table"
exit 0
