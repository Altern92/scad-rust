#!/bin/sh
set -eu

usage() { echo "usage: agent-loop.sh [--no-feedback] TASK_DIR" >&2; exit 4; }
no_feedback=0
if [ "${1:-}" = --no-feedback ]; then no_feedback=1; shift; fi
[ "$#" -eq 1 ] || usage
task_dir=$(CDPATH= cd -- "$1" && pwd)
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
checker=${SCAD_CHECK_BIN:-scad-check}
[ -f "$task_dir/task.md" ] || { echo "missing task.md" >&2; exit 4; }
[ -f "$here/prompt.md" ] || { echo "missing prompt.md" >&2; exit 4; }
command -v jq >/dev/null 2>&1 || { echo "jq is required" >&2; exit 4; }
if [ -z "${LLM_CMD:-}" ] && { [ -z "${LLM_API_KEY:-}" ] || [ -z "${LLM_BASE_URL:-}" ] || [ -z "${LLM_MODEL:-}" ]; }; then
    echo "set LLM_CMD, or LLM_API_KEY, LLM_BASE_URL and LLM_MODEL" >&2; exit 4
fi
if [ -z "${LLM_CMD:-}" ] && ! command -v curl >/dev/null 2>&1; then echo "curl is required for a remote endpoint" >&2; exit 4; fi

max_rounds=${AGENT_LOOP_MAX_ROUNDS:-4}
case "$max_rounds" in ''|*[!0-9]*) usage ;; esac
[ "$max_rounds" -ge 1 ] && [ "$max_rounds" -le 8 ] || { echo "round limit must be 1..8" >&2; exit 4; }
[ "$no_feedback" -eq 0 ] || max_rounds=1
max_requests=${AGENT_LOOP_MAX_REQUESTS:-8}
case "$max_requests" in ''|*[!0-9]*) usage ;; esac
[ "$max_requests" -ge "$max_rounds" ] && [ "$max_requests" -le 16 ] || { echo "request cap must be >= rounds and <= 16" >&2; exit 4; }

refuse() { echo "agent-loop: $1" >&2; exit 4; }
# A symlink in the task would be copied into the project copy and followed by the writes below.
if [ -n "$(find "$task_dir" -type l -print 2>/dev/null | head -n 1)" ]; then
    refuse "the task directory contains a symlink"
fi

tmp=$(mktemp -d "${TMPDIR:-/tmp}/agent-loop.XXXXXX")
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
project_dir="$tmp/project"
mkdir "$project_dir"
cp -R "$task_dir"/. "$project_dir"/
project_real=$(CDPATH= cd -- "$project_dir" && pwd -P)

# The file the model's answer overwrites must be a regular .scad path inside the project copy.
check_target() {
    case "$1" in *.scad) ;; *) refuse "target does not end in .scad: $1" ;; esac
    [ ! -L "$1" ] || refuse "target is a symlink: $1"
    parent_real=$(CDPATH= cd -- "$(dirname -- "$1")" 2>/dev/null && pwd -P) || refuse "target directory does not exist: $1"
    case "$parent_real" in
        "$project_real"|"$project_real"/*) ;;
        *) refuse "target resolves outside the project: $1" ;;
    esac
}
target_rel=$(jq -r '.target // empty' "$project_dir/agent-loop.json" 2>/dev/null || true)
if [ -n "$target_rel" ]; then
    case "$target_rel" in /*) refuse "target is absolute: $target_rel" ;; esac
    case "/$target_rel/" in */../*) refuse "target has a .. part: $target_rel" ;; esac
    target="$project_dir/$target_rel"
else
    target=$(find "$project_dir" -type f -name '*.scad' | sort | head -n 1)
fi
if [ -n "$target" ]; then check_target "$target"; fi
task_text=$(cat "$project_dir/task.md")
system_text=$(cat "$here/prompt.md")
project_context=$(find "$project_dir" -type f \( -name '*.json' -o -name '*.scad' \) ! -name run.json ! -path "$project_dir/build/*" -print | sort | while IFS= read -r f; do printf '\n--- %s ---\n' "${f#"$project_dir"/}"; cat "$f"; done)
feedback=''
rounds=0 requests=0 total_tokens=0 final=INCONCLUSIVE
round_json='[]'
start=$(date +%s)

while [ "$rounds" -lt "$max_rounds" ] && [ "$requests" -lt "$max_requests" ]; do
    rounds=$((rounds + 1))
    user_text=$(printf 'TASK:\n%s\n\nPROJECT FILES:\n%s\n' "$task_text" "$project_context")
    if [ -n "$feedback" ]; then user_text=$(printf '%s\nSCAD-CHECK FEEDBACK (repair these findings):\n%s' "$user_text" "$feedback"); fi
    jq -n --arg model "${LLM_MODEL:-offline-stub}" --arg system "$system_text" --arg user "$user_text" \
      '{model:$model,messages:[{role:"system",content:$system},{role:"user",content:$user}]}' > "$tmp/request.json"
    response_ok=0 attempt=0
    while [ "$attempt" -lt 4 ]; do
        [ "$requests" -lt "$max_requests" ] || break
        requests=$((requests + 1))
        attempt=$((attempt + 1))
        if [ -n "${LLM_CMD:-}" ]; then
            if sh -c "$LLM_CMD" < "$tmp/request.json" > "$tmp/response.json" 2>/dev/null; then response_ok=1; break; fi
        else
            (umask 077; printf 'header = "Content-Type: application/json"\nheader = "Authorization: Bearer %s"\n' "$LLM_API_KEY" > "$tmp/curl.conf")
            status=$(curl --silent --show-error --max-time 45 -o "$tmp/response.json" -w '%{http_code}' \
              --config "$tmp/curl.conf" \
              --data-binary "@$tmp/request.json" "${LLM_BASE_URL%/}/chat/completions" 2>/dev/null || true)
            case "$status" in 2*) response_ok=1; break ;; 429|5*|000|'') ;; *) break ;; esac
        fi
        [ "$attempt" -lt 4 ] && [ "$requests" -lt "$max_requests" ] && sleep "$attempt"
    done
    [ "$response_ok" -eq 1 ] || { final=INCONCLUSIVE; break; }
    tokens=$(jq -r '.usage.total_tokens // 0' "$tmp/response.json" 2>/dev/null || echo 0)
    case "$tokens" in *[!0-9]*|'') tokens=0 ;; esac
    total_tokens=$((total_tokens + tokens))
    content=$(jq -r '.choices[0].message.content // empty' "$tmp/response.json")
    scad=$(printf '%s\n' "$content" | sed -n '/^```openscad[[:space:]]*$/,/^```[[:space:]]*$/p' | sed '1d;$d')
    if [ -z "$scad" ]; then
        final=INCONCLUSIVE
        round_json=$(printf '%s' "$round_json" | jq --arg verdict "$final" '. + [{verdict:$verdict,findings:"INCONCLUSIVE: model response did not contain a fenced openscad block."}]')
        break
    fi
    # This demo accepts one source file per task and keeps the checker contract files intact.
    if [ -z "$target" ]; then
        final=INCONCLUSIVE
        round_json=$(printf '%s' "$round_json" | jq --arg verdict "$final" '. + [{verdict:$verdict,findings:"INCONCLUSIVE: project has no target SCAD file."}]')
        break
    fi
    printf '%s\n' "$scad" > "$target"
    check_out="$tmp/check.$rounds.log"
    check_rc=0
    "$checker" validate --project-dir "$project_dir" --all > "$check_out" 2>&1 || check_rc=$?
    test_file=''
    if [ -f "$project_dir/scad_tests.json" ]; then test_file=scad_tests.json
    elif [ -f "$project_dir/requirements/scad_tests.json" ]; then test_file=requirements/scad_tests.json
    fi
    if [ -n "$test_file" ]; then "$checker" test --project-dir "$project_dir" "$test_file" >> "$check_out" 2>&1 || check_rc=$?; fi
    lines=$(awk '/FAIL|INCONCLUSIVE|UNVERIFIED|NOT CHECKED|NOT VERIFIED|[Hh]int:|^HINT:|^NEXT:/ {print; n++; if (n>=40) exit}' "$check_out" | head -c 4096)
    if grep -Eq '(^|[^A-Z])(FAIL|INCONCLUSIVE|UNVERIFIED|NOT CHECKED|NOT VERIFIED)([^A-Z]|$)' "$check_out"; then
        final=$(awk '/FAIL|INCONCLUSIVE|UNVERIFIED|NOT CHECKED|NOT VERIFIED/ { if ($0 ~ /FAIL/) f=1; if ($0 ~ /INCONCLUSIVE/) i=1; if ($0 ~ /UNVERIFIED|NOT CHECKED|NOT VERIFIED/) u=1 } END { if(f) print "FAIL"; else if(i) print "INCONCLUSIVE"; else if(u) print "UNVERIFIED" }' "$check_out")
        [ -n "$lines" ] || lines="Checker returned $final (exit $check_rc)."
    elif [ "$check_rc" -eq 0 ] && grep -q 'All executed checks passed' "$check_out"; then
        final=PASS; lines='PASS: All executed checks passed.'
    else
        final=INCONCLUSIVE; lines="INCONCLUSIVE: checker exit $check_rc; no complete PASS record."
    fi
    round_json=$(printf '%s' "$round_json" | jq --arg verdict "$final" --arg lines "$lines" '. + [{verdict:$verdict,findings:$lines}]')
    [ "$final" = PASS ] && break
    [ "$no_feedback" -eq 0 ] || break
    feedback=$lines
done
elapsed=$(($(date +%s) - start))
out_root=${AGENT_LOOP_OUT_DIR:-./agent-loop-out}
task_name=$(basename "$task_dir")
out_dir="$out_root/$task_name"
mkdir -p "$out_dir"
jq -n --argjson rounds "$rounds" --argjson results "$round_json" --arg final "$final" \
 --argjson tokens "$total_tokens" --argjson wall "$elapsed" --argjson requests "$requests" \
 '{rounds:$rounds,per_round:$results,final_verdict:$final,total_tokens:$tokens,wall_time_seconds:$wall,requests:$requests}' > "$out_dir/run.json"
printf 'final verdict: %s (%s rounds)\n' "$final" "$rounds"
[ "$final" = PASS ]
