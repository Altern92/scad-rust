#!/bin/bash
set -euo pipefail
fixture_dir=$(cd "$(dirname "$0")" && pwd)
example_dir=$(cd "$fixture_dir/../../../examples/agent-loop" && pwd)
checker=${SCAD_CHECK_BIN:?SCAD_CHECK_BIN is required}
if ! command -v jq >/dev/null 2>&1; then echo 'SKIP agent_loop: jq missing'; exit 0; fi
if ! command -v "${OPENSCAD:-openscad}" >/dev/null 2>&1 && [ ! -x "${OPENSCAD:-}" ]; then echo 'SKIP agent_loop: OpenSCAD missing'; exit 0; fi
if ! "$checker" env-gate --project-dir "$fixture_dir" >/dev/null 2>&1; then echo 'SKIP agent_loop: OpenSCAD unavailable'; exit 0; fi
tmp=$(mktemp -d "${TMPDIR:-/tmp}/agent-loop-test.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
export PATH="$fixture_dir:$PATH"
export LLM_CMD="$fixture_dir/stub.sh" LLM_API_KEY='secret-test-key-do-not-print' LLM_BASE_URL='https://invalid.example/v1' LLM_MODEL='offline-test'
export SCAD_CHECK_BIN="$checker" AGENT_LOOP_MAX_ROUNDS=2 AGENT_LOOP_MAX_REQUESTS=2
export STUB_REQUEST_DIR="$tmp/requests"
for name in shaft_guide screw_pilot; do cp -R "$example_dir/tasks/$name" "$tmp/$name"; done
export STUB_COUNT_FILE="$tmp/loop.count"
if "$example_dir/agent-loop.sh" "$tmp/shaft_guide" > "$tmp/loop.log" 2>&1; then :; else echo 'repair loop unexpectedly failed' >&2; exit 1; fi
jq -e '.rounds == 2 and .per_round[0].verdict == "FAIL" and .per_round[1].verdict == "PASS" and .final_verdict == "PASS" and .total_tokens == 34 and .requests == 2 and (.wall_time_seconds|type == "number")' "$tmp/shaft_guide/run.json" >/dev/null
jq -e '.messages[1].content | contains("SCAD-CHECK FEEDBACK") and contains("FAIL")' "$tmp/requests/2.json" >/dev/null
if grep -R -F "$LLM_API_KEY" "$tmp/loop.log" "$tmp/shaft_guide/run.json"; then echo 'API key leaked into output'; exit 1; fi
export STUB_COUNT_FILE="$tmp/base.count"
if "$example_dir/agent-loop.sh" --no-feedback "$tmp/screw_pilot" > "$tmp/base.log" 2>&1; then echo 'one-shot baseline unexpectedly passed'; exit 1; fi
jq -e '.rounds == 1 and .per_round[0].verdict == "FAIL" and .final_verdict == "FAIL"' "$tmp/screw_pilot/run.json" >/dev/null
if grep -R -F "$LLM_API_KEY" "$tmp/base.log" "$tmp/screw_pilot/run.json"; then echo 'API key leaked into baseline output'; exit 1; fi
if env -u LLM_CMD "$example_dir/bench.sh" --output "$tmp/bench" > "$tmp/bench.log" 2>&1; then echo 'bench accepted a real endpoint without the cost flag'; exit 1; fi
grep -q 'Maximum requests:' "$tmp/bench.log"
grep -q -- '--i-accept-api-cost' "$tmp/bench.log"

# Every task's untouched reference project must pass before any defect is seeded.
for task in "$example_dir"/tasks/*; do
    name=$(basename "$task")
    project="$tmp/task-$name"
    cp -R "$task" "$project"
    "$checker" validate --project-dir "$project" --all > "$tmp/task-$name.pass" 2>&1
    grep -q 'All executed checks passed' "$tmp/task-$name.pass"
done

for ref in shaft_guide screw_pilot hinge_pin bracket_boss alignment_dowel; do
    project="$tmp/ref-$ref"
    cp -R "$example_dir/tasks/$ref" "$project"
    cp "$example_dir/references/$ref.scad" "$project/parts/peg.scad"
    "$checker" validate --project-dir "$project" --all > "$tmp/$ref.pass" 2>&1
    grep -q 'All executed checks passed' "$tmp/$ref.pass"
    awk '{sub(/cylinder\(d=[0-9.]+,/, "cylinder(d=99,"); print}' "$example_dir/references/$ref.scad" > "$project/parts/peg.scad"
    if "$checker" validate --project-dir "$project" --all > "$tmp/$ref.fail" 2>&1; then echo "$ref broken variant unexpectedly passed"; exit 1; fi
    grep -q 'FAIL' "$tmp/$ref.fail"
done
