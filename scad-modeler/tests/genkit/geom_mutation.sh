#!/usr/bin/env bash
# Geometry-only mutation audit, implemented with the Rust emitter and POSIX text tools.
set -uo pipefail
tests="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$tests/../.." && pwd)"
bin=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
baseline=$tests/geom_mutation_baseline.tsv
only=; update=0; tsv=; jobs=1
while [ "$#" -gt 0 ]; do
    case "$1" in
        --only) only=$2; shift 2 ;;
        --update-baseline) update=1; shift ;;
        --tsv) tsv=$2; shift 2 ;;
        --jobs) jobs=$2; shift 2 ;;
        *) echo "usage: geom_mutation.sh [--only names] [--jobs N] [--tsv FILE] [--update-baseline]" >&2; exit 4 ;;
    esac
done
command -v "${OPENSCAD:-openscad}" >/dev/null 2>&1 || { echo "ERROR: openscad not on PATH" >&2; exit 4; }
tmp=$(mktemp -d "${TMPDIR:-/tmp}/geom_mutation.XXXXXX")
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
rows=$tmp/rows.tsv; : > "$rows"
fmt() { awk -v n="$1" 'BEGIN { printf "%.4f", n }' | sed -E 's/0+$//;s/\.$//'; }
allowed() { [ -z "$only" ] || case ",$only," in *,$1,*) true;; *) false;; esac; }
emit_one() {
    fixture=$1; param=$2; raw=$3; label=$4; new=$5; source=$6
    dest=$tmp/work/part.scad
    awk -v old="$param = $raw" -v new="$param = $new" 'index($0,old){p=index($0,old); $0=substr($0,1,p-1) new substr($0,p+length(old))} {print}' "$source" > "$dest"
    log=$tmp/render.log
    if ! (cd "$tmp/work" && "${OPENSCAD:-openscad}" -o probe.stl part.scad) >"$log" 2>&1; then
        if grep -qi 'assert' "$log"; then outcome=killed_assert; detail=$(grep -m1 'ERROR' "$log")
        else outcome=error; detail=$(head -1 "$log"); fi
    else
        (cd "$tmp/work" && "$bin" validate part.scad) >"$log" 2>&1; rc=$?
        if [ "$rc" -eq 0 ]; then outcome=survived; detail=
        else outcome=killed_gate; detail=$(grep '^CHECK_RESULT ' "$log" | awk -F'[ =]' '$3=="FAIL" || $3=="INCONCLUSIVE" {printf "%s%s",sep,$2;sep=","}')
            [ -n "$detail" ] || detail="exit $rc"
        fi
    fi
    printf '%s\t%s\t%s\t%s\t%s\n' "$fixture" "$param" "$label" "$outcome" "$detail" >> "$rows"
}
mutate() {
    fixture=$1; param=$2; raw=$3; source=$4
    if [[ $raw == *'"'* ]]; then
        value=${raw//\"/}
        case "$value" in M2) next=M2.5;; M2.5) next=M3;; M3) next=M4;; M4) next=M5;; M5) next=M6;; M6) next=M8;; M8) next=M10;; M10) next=M12;; M12) next=M10;; *) return;; esac
        emit_one "$fixture" "$param" "$raw" "$value->$next" "\"$next\"" "$source"
    elif [[ $raw =~ ^-?[0-9]+([.][0-9]+)?$ ]]; then
        plus=$(fmt "$(awk -v n="$raw" 'BEGIN{print n+0.2}')")
        emit_one "$fixture" "$param" "$raw" '+0.2mm' "$plus" "$source"
        if [ "$raw" != 0 ]; then
            scaled=$(fmt "$(awk -v n="$raw" 'BEGIN{print n*0.6}')")
            emit_one "$fixture" "$param" "$raw" x0.6 "$scaled" "$source"
        fi
    elif [ "$raw" = true ]; then emit_one "$fixture" "$param" "$raw" true-false false "$source"
    elif [ "$raw" = false ]; then emit_one "$fixture" "$param" "$raw" false-true true "$source"
    fi
}
for fixture_json in "$tests"/fixtures/*.json; do
    fixture=${fixture_json##*/}; fixture=${fixture%.json}
    allowed "$fixture" || continue
    mkdir -p "$tmp/work"
    if ! "$bin" emit-part "$fixture_json" -o "$tmp/work/part.scad" --kit-root "$root/kit" >"$tmp/emit.log" 2>&1; then
        echo "ERROR: cannot emit $fixture: $(head -1 "$tmp/emit.log")" >&2; exit 4
    fi
    source=$tmp/work/part.scad
    call=$(grep -m1 '^kit_[A-Za-z0-9_]*(.*);$' "$source" || true)
    [ -n "$call" ] || { echo "ERROR: no module call in $fixture" >&2; exit 4; }
    args=${call#*(}; args=${args%);}
    printf '%s\n' "$args" | awk -F', ' '{for(i=1;i<=NF;i++){p=$i; sub(/[[:space:]]*=.*/,"",p); v=$i; sub(/^[^=]*=[[:space:]]*/,"",v); print p "|" v}}' |
    while IFS='|' read -r param raw; do mutate "$fixture" "$param" "$raw" "$source"; done
    rm -rf "$tmp/work"
done
if [ -n "$tsv" ]; then { printf 'fixture\tparam\tmutation\toutcome\tdetail\n'; cat "$rows"; } > "$tsv"; fi
known_survivors=0; new=0; killed=0; asserts=0; errors=0
while IFS="$(printf '\t')" read -r fixture param label outcome detail; do
    case "$outcome" in
        survived) if awk -F '\t' -v f="$fixture" -v p="$param" -v m="$label" '$1==f&&$2==p&&$3==m{found=1} END{exit !found}' "$baseline"; then tag=SURV; known_survivors=$((known_survivors+1)); else tag='SURV NEW'; new=$((new+1)); fi ;;
        killed_gate) tag=KILL; killed=$((killed+1)) ;;
        killed_assert) tag=ASRT; asserts=$((asserts+1)) ;;
        *) tag=ERR; errors=$((errors+1)) ;;
    esac
    printf '%-8s %-18s %-12s %-10s %s\n' "$tag" "$fixture" "$param" "$label" "$detail"
done < "$rows"
printf '%s mutants: %s killed by gates, %s by asserts, %s known survivors, %s new survivors, %s harness errors (%s workers requested)\n' \
    "$(wc -l < "$rows" | tr -d ' ')" "$killed" "$asserts" "$known_survivors" "$new" "$errors" "$jobs"
if [ "$update" -eq 1 ]; then
    { printf '# Known geometric blind spots: mutants that change geometry but pass the gates.\n# fixture\tparam\tmutation\treason\n';
      while IFS="$(printf '\t')" read -r fixture param label outcome detail; do
          [ "$outcome" = survived ] || continue
          reason=$(awk -F '\t' -v f="$fixture" -v p="$param" -v m="$label" '$1==f&&$2==p&&$3==m{print $4}' "$baseline")
          [ -n "$reason" ] || reason='TODO: reason'
          printf '%s\t%s\t%s\t%s\n' "$fixture" "$param" "$label" "$reason"
      done < "$rows"
    } > "$baseline"
    echo "baseline written: $baseline"
    exit 0
fi
[ "$errors" -eq 0 ] || exit 4
[ "$new" -eq 0 ]
