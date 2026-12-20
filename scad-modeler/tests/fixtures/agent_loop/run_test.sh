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
find "$tmp/shaft_guide" -type f -exec shasum -a 256 {} \; | sort > "$tmp/before.sha"
export STUB_COUNT_FILE="$tmp/loop.count"
export AGENT_LOOP_OUT_DIR="$tmp/out"
if "$example_dir/agent-loop.sh" "$tmp/shaft_guide" > "$tmp/loop.log" 2>&1; then :; else echo 'repair loop unexpectedly failed' >&2; exit 1; fi
jq -e '.rounds == 2 and .per_round[0].verdict == "FAIL" and .per_round[1].verdict == "PASS" and .final_verdict == "PASS" and .total_tokens == 34 and .requests == 2 and (.wall_time_seconds|type == "number")' "$tmp/out/shaft_guide/run.json" >/dev/null
jq -e '.messages[1].content | contains("SCAD-CHECK FEEDBACK") and contains("FAIL")' "$tmp/requests/2.json" >/dev/null
find "$tmp/shaft_guide" -type f -exec shasum -a 256 {} \; | sort > "$tmp/after.sha"
cmp "$tmp/before.sha" "$tmp/after.sha"
if ! jq -e '.messages[1].content | contains("\n") and (contains("\\n")|not)' "$tmp/requests/1.json" >/dev/null; then echo 'request did not contain real newlines'; exit 1; fi
if grep -R -F "$LLM_API_KEY" "$tmp/loop.log" "$tmp/out/shaft_guide/run.json"; then echo 'API key leaked into output'; exit 1; fi
export STUB_COUNT_FILE="$tmp/base.count"
if "$example_dir/agent-loop.sh" --no-feedback "$tmp/screw_pilot" > "$tmp/base.log" 2>&1; then echo 'one-shot baseline unexpectedly passed'; exit 1; fi
jq -e '.rounds == 1 and .per_round[0].verdict == "FAIL" and .final_verdict == "FAIL"' "$tmp/out/screw_pilot/run.json" >/dev/null
if grep -R -F "$LLM_API_KEY" "$tmp/base.log" "$tmp/out/screw_pilot/run.json"; then echo 'API key leaked into baseline output'; exit 1; fi
if env -u LLM_CMD "$example_dir/bench.sh" --output "$tmp/bench" > "$tmp/bench.log" 2>&1; then echo 'bench accepted a real endpoint without the cost flag'; exit 1; fi
grep -q 'Maximum requests:' "$tmp/bench.log"
grep -q -- '--i-accept-api-cost' "$tmp/bench.log"

# Exercise the remote transport through a stub curl and inspect its argv.
mkdir "$tmp/curl-bin"
cat > "$tmp/curl-bin/curl" <<'CURL_STUB'
#!/bin/sh
printf '%s\n' "$@" > "$STUB_CURL_ARGV"
out=''
while [ "$#" -gt 0 ]; do
    if [ "$1" = -o ]; then out=$2; shift 2; else shift; fi
done
cp "$STUB_CURL_RESPONSE" "$out"
printf '200'
CURL_STUB
chmod +x "$tmp/curl-bin/curl"
printf '%s\n' '{"choices":[{"message":{"content":"```openscad\n// NO_BBOX: test\n// NO_THROUGH_HOLES_CHECK: test\n// NO_RETENTION: test\ninclude <../params.scad>\nmodule peg() { cylinder(d=99, h=12, $fn=128); }\npeg();\n```"}}],"usage":{"total_tokens":1}}' > "$tmp/curl-response.json"
export STUB_CURL_ARGV="$tmp/curl.argv" STUB_CURL_RESPONSE="$tmp/curl-response.json" PATH="$tmp/curl-bin:$PATH"
unset LLM_CMD
if "$example_dir/agent-loop.sh" --no-feedback "$tmp/screw_pilot" > "$tmp/curl.log" 2>&1; then echo 'curl broken design unexpectedly passed'; exit 1; fi
if grep -F "$LLM_API_KEY" "$tmp/curl.argv"; then echo 'API key appeared in curl argv'; exit 1; fi
export LLM_CMD="$fixture_dir/stub.sh"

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
