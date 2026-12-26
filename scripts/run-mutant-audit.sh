#!/usr/bin/env bash
# Run one reviewable shard of the weekly cargo-mutants audit.
set -uo pipefail

if [ "$#" -ne 2 ]; then
  echo "usage: run-mutant-audit.sh DIFF SHARD" >&2
  exit 4
fi

diff_file=$1
shard=$2
if [[ ! "$shard" =~ ^[0-7]/8$ ]]; then
  echo "invalid shard: $shard" >&2
  exit 4
fi

summary=${GITHUB_STEP_SUMMARY:-}
if [ ! -s "$diff_file" ]; then
  echo "No Rust diff; no mutants to audit."
  if [ -n "$summary" ]; then
    echo "No Rust diff; no mutants to audit." >> "$summary"
  fi
  exit 0
fi

rc=0
cargo mutants --in-place --in-diff "$diff_file" --shard "$shard" --profile release --test-tool nextest -- --profile ci || rc=$?

case "$rc" in
  0)
    echo "cargo-mutants shard $shard: all viable mutants caught (or no mutants in shard)." >> "${summary:-/dev/null}"
    exit 0
    ;;
  2|3)
    missed_count=0
    timeout_count=0
    if [ -s "mutants.out/missed.txt" ]; then
      missed_count=$(( $(wc -l < "mutants.out/missed.txt") ))
    fi
    if [ -s "mutants.out/timeout.txt" ]; then
      timeout_count=$(( $(wc -l < "mutants.out/timeout.txt") ))
    fi
    echo "::warning::cargo-mutants shard $shard reported $missed_count missed mutant(s) and $timeout_count timed out mutant(s); add survivors to the test backlog."
    {
      if [ -s "mutants.out/missed.txt" ]; then
        echo "### cargo-mutants shard $shard: missed mutants"
        echo '```text'
        cat "mutants.out/missed.txt"
        echo '```'
      fi
      if [ -s "mutants.out/timeout.txt" ]; then
        echo "### cargo-mutants shard $shard: timed out mutants"
        echo '```text'
        cat "mutants.out/timeout.txt"
        echo '```'
      fi
    } >> "${summary:-/dev/null}"
    exit 0
    ;;
  *)
    echo "cargo-mutants shard $shard failed with exit code $rc" >&2
    exit "$rc"
    ;;
esac
