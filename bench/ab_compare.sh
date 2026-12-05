#!/usr/bin/env bash
set -uo pipefail

usage() {
    printf 'Usage: %s --a BIN_A --b BIN_B PROJECT_DIR...\n' "${0##*/}" >&2
    exit 4
}

bin_a=
bin_b=
while (($#)); do
    case "$1" in
        --a) (($# >= 2)) || usage; bin_a=$2; shift 2 ;;
        --b) (($# >= 2)) || usage; bin_b=$2; shift 2 ;;
        --*) usage ;;
        *) break ;;
    esac
done
[[ -n "$bin_a" && -n "$bin_b" && $# -gt 0 ]] || usage
[[ -x "$bin_a" && -x "$bin_b" ]] || usage
bin_a=$(cd "$(dirname "$bin_a")" && pwd)/$(basename "$bin_a")
bin_b=$(cd "$(dirname "$bin_b")" && pwd)/$(basename "$bin_b")

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
validator="$repo/scad-modeler/scripts/validate_scad.sh"
scratch=$(mktemp -d) || exit 2
trap 'rm -rf "$scratch"' EXIT
overall=0

run_side() {
    local binary=$1 source=$2 dest=$3 raw=$4 normalized=$5 rc
    mkdir -p "$dest" || return 1
    cp -R "$source"/. "$dest"/ || return 1
    (cd "$dest" && SCAD_CHECK_BIN="$binary" bash "$validator" --all) >"$raw" 2>&1
    rc=$?
    if ((rc > 5)); then return 1; fi
    {
        grep '^CHECK_RESULT ' "$raw" || true
        printf 'EXIT_CODE %s\n' "$rc"
    } | sed "s|$scratch|<TEMP>|g" | sed -E 's/[0-9]+([.][0-9]+)?(ms|s)([[:space:]]|$)/<TIME>\3/g' > "$normalized"
    return 0
}

project_no=0
for project in "$@"; do
    ((project_no+=1))
    if [[ ! -d "$project" ]]; then
        printf '%s: NOT RUN (not a directory)\n' "$project"
        overall=2
        continue
    fi
    abs_project=$(cd "$project" 2>/dev/null && pwd) || {
        printf '%s: NOT RUN (cannot access project)\n' "$project"
        overall=2
        continue
    }
    base="$scratch/project-$project_no"
    if ! run_side "$bin_a" "$abs_project" "$base/a" "$base/a.raw" "$base/a.txt" ||
       ! run_side "$bin_b" "$abs_project" "$base/b" "$base/b.raw" "$base/b.txt"; then
        printf '%s: NOT RUN (validation could not be run)\n' "$project"
        overall=2
        continue
    fi
    if cmp -s "$base/a.txt" "$base/b.txt"; then
        printf '%s: same\n' "$project"
    else
        n=$(diff -U 0 "$base/a.txt" "$base/b.txt" | awk '/^[-+][^-+]/ {n++} END {print n+0}')
        printf '%s: %s lines differ\n' "$project" "$n"
        diff -u --label A --label B "$base/a.txt" "$base/b.txt" || true
        [[ $overall -eq 2 ]] || overall=3
    fi
done
exit "$overall"
