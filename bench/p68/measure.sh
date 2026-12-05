#!/bin/sh
# P68 "measure before cutting": per-run command counts and wall time from local Claude Code
# transcripts (*.jsonl), plus medians. Prints JSON with aggregate numbers only: no transcript
# text, prompts, commands or paths leave this script. Local only (needs jq; not run in CI).
# usage: bench/p68/measure.sh <transcript dir or .jsonl>...   e.g.
#   bench/p68/measure.sh ~/.claude/projects/*claude-skills-bench-runs-*
set -eu
command -v jq >/dev/null 2>&1 || { echo "measure.sh: jq is required" >&2; exit 4; }
[ $# -gt 0 ] || { echo "usage: measure.sh <transcript dir or .jsonl>..." >&2; exit 4; }
runs=""
for arg in "$@"; do
    if [ -d "$arg" ]; then files=$(find "$arg" -maxdepth 1 -name '*.jsonl' | sort); else files=$arg; fi
    for f in $files; do
        # Label = the part of the folder name after "bench-runs-" (a case id), else "run".
        label=$(basename "$(dirname "$f")" | sed -n 's/.*bench-runs-//p')
        run=$(jq -s --arg label "${label:-run}" '
          def uses: [.[] | select(.type == "assistant") | .message.content[]? | select(.type == "tool_use")];
          def results: [.[] | select(.type == "user") | .message.content[]? | select(type == "object" and .type == "tool_result")];
          def text: if type == "string" then . else ([.[]? | .text? // ""] | add // "") end;
          def secs: sub("\\.[0-9]+Z$"; "Z") | fromdateiso8601;
          (uses) as $u | (results) as $r
          | ([$u[] | select(.name == "Read" and ((.input.file_path // "") | test("(SKILL\\.md|/references/[^/]+)$"))) | .id]) as $docs
          | [.[] | select(.timestamp) | .timestamp] as $ts
          | {
              case: $label,
              tool_calls: ($u | length),
              bash_calls: ([$u[] | select(.name == "Bash")] | length),
              scad_check_calls: ([$u[] | select(.name == "Bash" and ((.input.command // "") | test("scad-check")))] | length),
              # scad-check or the Python-era checkers it replaced (validate_scad.sh, check_*.py).
              checker_calls: ([$u[] | select(.name == "Bash" and ((.input.command // "") | test("scad-check|validate_scad\\.sh|check_[a-z_]+\\.py")))] | length),
              doc_reads: ($docs | length),
              doc_bytes_read: ([$r[] | select(.tool_use_id as $id | $docs | index($id)) | .content | text | utf8bytelength] | add // 0),
              wall_s: (if ($ts | length) > 1 then (($ts | last | secs) - ($ts | first | secs)) else 0 end)
            }' "$f")
        runs="$runs$run
"
    done
done
printf '%s' "$runs" | jq -s '
  def median: sort | if length == 0 then null elif length % 2 == 1 then .[length / 2 | floor]
              else (.[length / 2 - 1] + .[length / 2]) / 2 end;
  def summary: {runs: length,
    median_tool_calls: (map(.tool_calls) | median), median_bash_calls: (map(.bash_calls) | median),
    median_scad_check_calls: (map(.scad_check_calls) | median), median_checker_calls: (map(.checker_calls) | median),
    median_doc_bytes_read: (map(.doc_bytes_read) | median), median_wall_s: (map(.wall_s) | median),
    total_wall_s: (map(.wall_s) | add)};
  {all: summary, part_tasks: (map(select(.case | startswith("t"))) | summary), runs: .}'
