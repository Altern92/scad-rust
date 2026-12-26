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
    if [ "$rc" -eq 2 ]; then
      label="missed mutants"
      file="missed.txt"
    else
      label="timed out mutants"
      file="timeout.txt"
    fi
    echo "::warning::cargo-mutants shard $shard reported $label; add survivors to the test backlog."
    {
      echo "### cargo-mutants shard $shard: $label"
      if [ -s "mutants.out/$file" ]; then
        echo '```text'
        cat "mutants.out/$file"
        echo '```'
      else
        echo "cargo-mutants returned $rc; $file is empty or absent."
      fi
    } >> "${summary:-/dev/null}"
    exit 0
    ;;
  *)
    echo "cargo-mutants shard $shard failed with exit code $rc" >&2
    exit "$rc"
    ;;
esac
