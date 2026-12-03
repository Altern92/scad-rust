#!/bin/sh
# Run recorded GenKit briefs through the Rust emitter and validation CLI.
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
tests=$(CDPATH= cd -- "$here/.." && pwd)
root=$(CDPATH= cd -- "$tests/../.." && pwd)
scad_check_bin=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
briefs=$here/briefs.json
json=0
while [ "$#" -gt 0 ]; do
    case "$1" in
        --briefs) briefs=$2; shift 2 ;;
        --json) json=1; shift ;;
        *) echo "usage: run_p5.sh [--briefs FILE] [--json]" >&2; exit 4 ;;
    esac
done
tmp=$(mktemp -d "${TMPDIR:-/tmp}/genkit_p5.XXXXXX")
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
awk '
    /"id"[[:space:]]*:/ { v=$0; sub(/^.*"id"[[:space:]]*:[[:space:]]*/,"",v); sub(/[,[:space:]]*$/,"",v); id=v }
    /"brief"[[:space:]]*:/ { v=$0; sub(/^.*"brief"[[:space:]]*:[[:space:]]*"/,"",v); sub(/"[,[:space:]]*$/,"",v); brief=v }
    /"kind"[[:space:]]*:/ { v=$0; sub(/^.*"kind"[[:space:]]*:[[:space:]]*"/,"",v); sub(/"[,[:space:]]*$/,"",v); kind=v }
    /"params"[[:space:]]*:/ { v=$0; sub(/^.*"params"[[:space:]]*:[[:space:]]*/,"",v); sub(/,[[:space:]]*$/,"",v); params=v }
    /"note"[[:space:]]*:/ { v=$0; sub(/^.*"note"[[:space:]]*:[[:space:]]*"/,"",v); sub(/"[,[:space:]]*$/,"",v); note=v; printf "%s|%s|%s|%s|%s\n",id,kind,brief,params,note }
' "$briefs" > "$tmp/rows"
pass=0; refused=0; fail=0
while IFS='|' read -r id kind brief params note; do
    [ -n "$id" ] || continue
    req=$tmp/req_$id.json
    outdir=$tmp/project_$id
    mkdir -p "$outdir"
    printf '{"version":1,"kind":"%s","params":%s,"assumptions":["%s"],"source":{"brief":"%s","date":"2026-11-01"}}\n' \
        "$kind" "$params" "$note" "$brief" > "$req"
    scad=$outdir/part.scad
    if "$scad_check_bin" emit-part "$req" -o "$scad" --kit-root "$root/kit" >"$tmp/emit_$id.log" 2>&1; then
        if [ "$kind" = custom ]; then
            echo "FAIL p5_$id: unsupported kind unexpectedly emitted"; fail=$((fail+1)); continue
        fi
        (cd "$outdir" && "$scad_check_bin" validate part.scad) >"$tmp/gate_$id.log" 2>&1 || true
        if grep -q '^COVERAGE:.* 0 failed, .* 0 inconclusive,' "$tmp/gate_$id.log"; then
            status=PASS; pass=$((pass+1)); detail='Rust CLI gates passed'
        else
            status=FAIL; fail=$((fail+1)); detail=$(grep -m1 '^COVERAGE:' "$tmp/gate_$id.log" || echo 'gates did not run')
        fi
    else
        rc=$?
        if [ "$kind" = custom ] && [ "$rc" -eq 4 ]; then
            status=REFUSED; refused=$((refused+1)); detail='unsupported kind was refused'
        else
            status=FAIL; fail=$((fail+1)); detail=$(head -1 "$tmp/emit_$id.log")
        fi
    fi
    if [ "$json" -eq 1 ]; then
        printf '{"id":%s,"kind":"%s","status":"%s","detail":"%s"}\n' "$id" "$kind" "$status" "$detail"
    else
        printf 'P5 %-2s %-16s %-7s %s\n' "$id" "$kind" "$status" "$detail"
    fi
done < "$tmp/rows"
printf 'P5 summary: %s pass; %s refused; %s fail\n' "$pass" "$refused" "$fail"
[ "$fail" -eq 0 ]
