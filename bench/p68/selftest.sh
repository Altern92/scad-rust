#!/bin/sh
# Self-check for measure.sh on a synthetic transcript with known counts; a wrong count fails.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
mkdir "$t/x-bench-runs-t9-demo"
cat > "$t/x-bench-runs-t9-demo/s.jsonl" <<'JSONL'
{"type":"user","timestamp":"2026-01-01T00:00:00.000Z","message":{"content":"make a part"}}
{"type":"assistant","timestamp":"2026-01-01T00:00:10.000Z","message":{"content":[{"type":"tool_use","id":"a","name":"Read","input":{"file_path":"/s/scad-modeler/SKILL.md"}},{"type":"tool_use","id":"b","name":"Bash","input":{"command":"scad-check validate --all"}}]}}
{"type":"user","timestamp":"2026-01-01T00:00:20.000Z","message":{"content":[{"type":"tool_result","tool_use_id":"a","content":"0123456789"},{"type":"tool_result","tool_use_id":"b","content":[{"type":"text","text":"ok"}]}]}}
{"type":"assistant","timestamp":"2026-01-01T00:01:00.000Z","message":{"content":[{"type":"tool_use","id":"c","name":"Bash","input":{"command":"bash scripts/validate_scad.sh parts/a.scad"}},{"type":"tool_use","id":"d","name":"Bash","input":{"command":"ls"}}]}}
JSONL
got=$("$here/measure.sh" "$t/x-bench-runs-t9-demo" | jq -c '.runs[0]')
want='{"case":"t9-demo","tool_calls":4,"bash_calls":3,"scad_check_calls":1,"checker_calls":2,"doc_reads":1,"doc_bytes_read":10,"wall_s":60}'
[ "$got" = "$want" ] || { echo "measure.sh selftest: got $got, want $want" >&2; exit 1; }
echo "measure.sh selftest: ok"
