#!/bin/sh
# External benchmark subset: run scad-check on public-dataset files listed in cases.tsv and compare
# exit codes (and bounding boxes where given) with independently known results. See README.md.
# Exit 0 when every case matches, 1 on any mismatch (including a panic, crash or timeout),
# 2 when data is missing or changed (run fetch.sh; nothing was checked), 4 on usage errors.
set -u

HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO=$(CDPATH= cd -- "$HERE/../.." && pwd)
DATA=${SCAD_BENCH_DATA:-$REPO/../datasets}
BIN=${SCAD_CHECK_BIN:-scad-check}
LIMIT=${SCAD_BENCH_TIMEOUT:-300}
ONLY=
while [ "$#" -gt 0 ]; do
    case $1 in
        --only) shift; [ "$#" -gt 0 ] || { echo 'missing --only pattern' >&2; exit 4; }; ONLY=$1 ;;
        -h|--help) echo 'usage: run.sh [--only SUBSTRING]   (SCAD_CHECK_BIN, SCAD_BENCH_DATA, SCAD_BENCH_TIMEOUT)'; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 4 ;;
    esac
    shift
done
command -v "$BIN" >/dev/null || [ -x "$BIN" ] || { echo "scad-check not found: $BIN" >&2; exit 4; }
if command -v sha256sum >/dev/null; then sha() { sha256sum "$1" | cut -d' ' -f1; }
else sha() { shasum -a 256 "$1" | cut -d' ' -f1; }; fi

missing=0
for line in $(awk -F'\t' 'NR > 1 { print $3 "|" $5 }' "$HERE/cases.tsv" | sort -u); do
    file=${line%%|*}; want=${line#*|}
    if [ ! -f "$DATA/$file" ]; then missing=$((missing + 1))
    elif [ "$(sha "$DATA/$file")" != "$want" ]; then printf 'changed: %s\n' "$file" >&2; missing=$((missing + 1)); fi
done
if [ "$missing" -gt 0 ]; then
    printf 'NOT CHECKED: %s data file(s) missing or changed in %s; run bench/external/fetch.sh\n' "$missing" "$DATA"
    exit 2
fi

# Sorted "x y z" of one STL, measured by scad-check stl-extent.
extent() { "$BIN" stl-extent "$1" 2>/dev/null | awk 'NF == 3 { print $1; print $2; print $3 }' | sort -g | tr '\n' ' '; }
# got dims vs spec "v:tol[%],v:tol[%],v:tol[%]" (sorted ascending); prints nothing when all match.
dims_diff() {
    awk -v got="$1" -v spec="$2" 'BEGIN {
        n = split(got, g, " "); m = split(spec, s, ",")
        if (n != 3 || m != 3) { printf " dims=%s(want %s)", got, spec; exit }
        for (i = 1; i <= 3; i++) {
            split(s[i], vt, ":"); v = vt[1] + 0; t = vt[2]
            tol = (t ~ /%$/) ? v * (substr(t, 1, length(t) - 1) / 100) : t + 0
            d = g[i] - v; if (d < 0) d = -d
            if (d > tol + 1e-9) bad = 1
        }
        if (bad) printf " dims=%s(want %s)", got, spec
    }'
}

root=${TMPDIR:-/tmp}/scad-external.$$
mkdir -p "$root" || exit 4
start=$(date +%s)
cases=0; bad=0
tab=$(printf '\t')
while IFS=$tab read -r id set file url hash licence command exits dims why; do
    [ "$id" = id ] && continue
    [ -z "$ONLY" ] || case $id in *"$ONLY"*) ;; *) continue ;; esac
    f=$DATA/$file; log=$root/$id.log; out=$root/$id.out
    case $command in
        export-step) set -- export-step --stl "$f" --deviation-mm 0.01 --output "$out.step" ;;
        printability) set -- check-printability --stl "$f" ;;
        stl-extent) set -- stl-extent "$f" ;;
        import-step) set -- import-step --step "$f" --output "$out.stl" ;;
        *) echo "unknown command in cases.tsv: $command ($id)" >&2; exit 4 ;;
    esac
    perl -e 'alarm shift; exec @ARGV or exit 127' "$LIMIT" "$BIN" "$@" >"$log" 2>&1
    rc=$?
    problems=
    case ",$exits," in *",$rc,"*) ;; *) problems=" exit=$rc(want $exits)" ;; esac
    [ "$rc" -eq 142 ] && problems="$problems timeout(${LIMIT}s)"
    grep -q 'panicked at' "$log" && problems="$problems panic"
    if [ "$dims" != - ] && [ "$rc" -eq 0 ]; then
        case $command in
            stl-extent) got=$(awk 'NF == 3 { print $1; print $2; print $3 }' "$log" | sort -g | tr '\n' ' ') ;;
            import-step) got=$(extent "$out.stl") ;;
            *) got= ;;
        esac
        problems="$problems$(dims_diff "$got" "$dims")"
    fi
    cases=$((cases + 1))
    if [ -z "$problems" ]; then
        printf 'ok    %-52s exit %s\n' "$id" "$rc"
    else
        bad=$((bad + 1))
        printf 'DIFF  %-52s%s\n' "$id" "$problems"
        sed -n '1,3p' "$log" | sed 's/^/      /'
    fi
done <"$HERE/cases.tsv"

printf '\n%s/%s external cases match; %s s\n' "$((cases - bad))" "$cases" "$(( $(date +%s) - start ))"
rm -rf "$root"
[ "$cases" -gt 0 ] && [ "$bad" -eq 0 ]
