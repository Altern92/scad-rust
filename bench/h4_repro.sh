#!/bin/sh
# AC-R6.2 / AC-R10.2: run bench/h4_mutants.sh twice on the same commit and compare the sorted
# caught, missed, timeout and unviable lists (see bench/H4_MUTANTS.md, "Reproduction").
# Usage: H4_OUT=<dir outside the repo> bench/h4_repro.sh <checker file stem> [function regex]
#        bench/h4_repro.sh --compare <output dir a> <output dir b>
# Exit 0 when the lists are identical, 1 when they differ, 4 on a usage or setup error.
# Like h4_mutants.sh it mutates in place: run it in a throwaway worktree.
set -u

compare() { # dir_a dir_b: each holds mutants.out/ as written by cargo-mutants --output
    for d in "$1" "$2"; do
        [ -d "$d/mutants.out" ] || { echo "setup error: $d/mutants.out missing" >&2; return 4; }
    done
    rc=0
    for list in caught missed timeout unviable; do
        a=$(sort "$1/mutants.out/$list.txt" 2>/dev/null)
        b=$(sort "$2/mutants.out/$list.txt" 2>/dev/null)
        n=$(printf '%s' "$a" | grep -c . || true)
        if [ "$a" = "$b" ]; then
            printf 'same  %-8s %s\n' "$list" "$n"
        else
            printf 'DIFF  %s\n' "$list"
            printf '%s\n' "$a" >"${TMPDIR:-/tmp}/h4_repro_a.$$"; printf '%s\n' "$b" >"${TMPDIR:-/tmp}/h4_repro_b.$$"
            diff "${TMPDIR:-/tmp}/h4_repro_a.$$" "${TMPDIR:-/tmp}/h4_repro_b.$$"
            rm -f "${TMPDIR:-/tmp}/h4_repro_a.$$" "${TMPDIR:-/tmp}/h4_repro_b.$$"
            rc=1
        fi
    done
    return $rc
}

if [ "${1:-}" = --compare ]; then
    [ "$#" -eq 3 ] || { echo 'usage: h4_repro.sh --compare DIR_A DIR_B' >&2; exit 4; }
    compare "$2" "$3"; exit $?
fi
[ "$#" -ge 1 ] || { echo 'usage: H4_OUT=DIR h4_repro.sh CHECKER [REGEX]' >&2; exit 4; }
out=${H4_OUT:?set H4_OUT to a directory outside the repository}
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
for run in a b; do
    rc=0
    H4_OUT="$out/$run" bash "$here/h4_mutants.sh" "$@" || rc=$?
    case $rc in 0|2) ;; *) echo "setup error: run $run: h4_mutants.sh exit $rc" >&2; exit 4 ;; esac  # 2 = survivors
done
compare "$out/a" "$out/b"
