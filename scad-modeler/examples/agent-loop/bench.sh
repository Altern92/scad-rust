#!/bin/sh
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
accept=0
out=${AGENT_LOOP_BENCH_OUT:-$here/bench-results}
while [ "$#" -gt 0 ]; do
    case "$1" in
        --i-accept-api-cost) accept=1; shift ;;
        --output) [ "$#" -ge 2 ] || { echo "--output requires a directory" >&2; exit 4; }; out=$2; shift 2 ;;
        *) echo "usage: bench.sh [--i-accept-api-cost] [--output DIR]" >&2; exit 4 ;;
    esac
done
set -- "$here"/tasks/*
task_count=$#
round_cap=${AGENT_LOOP_MAX_ROUNDS:-4}
request_cap=${AGENT_LOOP_MAX_REQUESTS:-8}
max_requests=$((task_count * request_cap * 2))
printf 'Maximum requests: %s (%s tasks × %s baseline cap + %s loop cap)\n' "$max_requests" "$task_count" "$request_cap" "$request_cap"
if [ -z "${LLM_CMD:-}" ] && [ "$accept" -ne 1 ]; then
    echo "Refusing real endpoint benchmark; pass --i-accept-api-cost to accept the request cap." >&2
    exit 4
fi
mkdir -p "$out"
json='[]'
printf '| task | baseline verdict | loop verdict | rounds |\n|---|---:|---:|---:|\n' > "$out/summary.md"
for task in "$here"/tasks/*; do
    name=$(basename "$task")
    baseline_dir=$(mktemp -d "${TMPDIR:-/tmp}/agent-loop-base.XXXXXX")
    loop_dir=$(mktemp -d "${TMPDIR:-/tmp}/agent-loop-loop.XXXXXX")
    cp -R "$task"/. "$baseline_dir"/
    cp -R "$task"/. "$loop_dir"/
    base_rc=0; loop_rc=0
    "$here/agent-loop.sh" --no-feedback "$baseline_dir" > "$out/$name.baseline.log" 2>&1 || base_rc=$?
    "$here/agent-loop.sh" "$loop_dir" > "$out/$name.loop.log" 2>&1 || loop_rc=$?
    base=$(jq -r '.final_verdict' "$baseline_dir/run.json")
    loop=$(jq -r '.final_verdict' "$loop_dir/run.json")
    rounds=$(jq -r '.rounds' "$loop_dir/run.json")
    printf '| %s | %s | %s | %s |\n' "$name" "$base" "$loop" "$rounds" >> "$out/summary.md"
    row=$(jq -n --arg task "$name" --arg baseline "$base" --arg loop "$loop" --argjson rounds "$rounds" '{task:$task,baseline_verdict:$baseline,loop_verdict:$loop,rounds:$rounds}')
    json=$(printf '%s' "$json" | jq --argjson row "$row" '. + [$row]')
    cp "$baseline_dir/run.json" "$out/$name.baseline.json"
    cp "$loop_dir/run.json" "$out/$name.loop.json"
    rm -rf "$baseline_dir" "$loop_dir"
    [ "$base_rc" -eq 0 ] || :
    [ "$loop_rc" -eq 0 ] || :
done
printf '%s\n' "$json" | jq '.' > "$out/summary.json"
printf 'Wrote %s and %s\n' "$out/summary.md" "$out/summary.json"
