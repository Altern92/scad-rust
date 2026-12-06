#!/bin/sh
# Measure repair proposals with a fresh validate run on a second project copy.
set -u
HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO=$(CDPATH= cd -- "$HERE/../.." && pwd)
BIN=${SCAD_CHECK_BIN:-scad-check}
[ -x "$BIN" ] || BIN=$(command -v "$BIN" 2>/dev/null || true)
[ -n "$BIN" ] && [ -x "$BIN" ] || { echo 'scad-check executable not found' >&2; exit 4; }
command -v jq >/dev/null 2>&1 || { echo 'jq is required to inspect --result-json output' >&2; exit 4; }
TMP=${TMPDIR:-/tmp}/scad-repair-bench.$$
mkdir -p "$TMP" || exit 4
trap 'rm -rf "$TMP"' 0 HUP INT TERM
SELFTEST=${REPAIR_BENCH_SELFTEST:-0}
BASELINE_ONLY=${REPAIR_BENCH_BASELINE_ONLY:-0}
FIXABLE=0; FIXED=0; MAX_TRIES=0; REGRESSIONS=0; NEG_OK=0; NEG_TOTAL=0
SELFTEST_PROPOSALS=0; SELFTEST_CAUGHT=0
BASELINE_FAILURE=0
ROWS=$TMP/rows
: > "$ROWS"
seed_value() {
    file=$1 name=$2 value=$3
    NAME=$name VALUE=$value awk 'BEGIN{done=0} { if (!done && $0 ~ "^[[:space:]]*" ENVIRON["NAME"] "[[:space:]]*=") { print ENVIRON["NAME"] " = " ENVIRON["VALUE"] ";"; done=1 } else print } END{if (!done) exit 1}' "$file" > "$file.tmp" && mv "$file.tmp" "$file"
}
apply_class() {
    d=$1 param=$2 class=$3
    case $class in
        not_repairable_protected) printf '%s\n' "$param" > "$d/limits.lock" ;;
        not_repairable_no_range)
            # No declared gain and a hole that no longer depends on the param: no range can be derived.
            jq 'del(.contacts[].fit.gain)' "$d/joints.json" > "$d/joints.tmp" && mv "$d/joints.tmp" "$d/joints.json"
            sed "s/+2\\*$param/+0.4/" "$d/parts/hole.scad" > "$d/parts/hole.tmp" && mv "$d/parts/hole.tmp" "$d/parts/hole.scad"
            ;;
        # A second fit on the same pair with a clearance 1 mm larger: fixing one breaks the other.
        fix_breaks_other_check) jq '.contacts += [.contacts[0] | .fit.clearance_mm += 1.0]' "$d/joints.json" > "$d/joints.tmp" && mv "$d/joints.tmp" "$d/joints.json" ;;
    esac
}
rank_check() { case $1 in PASS) echo 0;; ADVISORY) echo 1;; SKIP|NOT_APPLICABLE) echo 2;; INCONCLUSIVE) echo 3;; FAIL) echo 4;; *) echo 4;; esac; }
while IFS="$(printf '\t')" read -r id project param bad class; do
    [ -n "$id" ] || continue
    [ "$id" = case_id ] && continue
    src=$HERE/$project
    [ -d "$src" ] || { echo "missing project: $src" >&2; exit 4; }
    key=$(printf '%s' "$project" | tr '/ ' '__')
    base=$TMP/base-$key
    if [ ! -f "$base.json" ]; then
        cp -R "$src" "$base" || exit 4
        (cd "$base" && "$BIN" validate --all --result-json "$base.json" >/dev/null 2>&1)
        brc=$?
        printf '%s' "$brc" > "$base.rc"
        [ -s "$base.json" ] || { echo "baseline unavailable for $project (exit $brc)" >&2; exit 4; }
        fits=$(jq -r '[.records[] | select(.check | test("fit"; "i")) | .verdict] | first // "NOT_CHECKED"' "$base.json")
        fails=$(jq -r '[.records[] | select(.verdict == "FAIL") | .check] | join(",")' "$base.json")
        printf 'BASELINE %s fits=%s fails=%s\n' "$project" "$fits" "${fails:-none}"
        [ -z "$fails" ] || BASELINE_FAILURE=1
    fi
    if [ "$BASELINE_ONLY" = 1 ]; then
        continue
    fi
    repair_dir=$TMP/$id-repair; cp -R "$src" "$repair_dir" || exit 4
    apply_class "$repair_dir" "$param" "$class"
    seed_value "$repair_dir/params.scad" "$param" "$bad" || { echo "cannot seed $id" >&2; exit 4; }
    repair_json=$TMP/$id-repair.json
    (cd "$repair_dir" && "$BIN" repair . --max-tries 2 --result-json "$repair_json" >/dev/null 2>&1)
    repair_rc=$?
    [ -s "$repair_json" ] || { echo "repair result missing for $id (exit $repair_rc)" >&2; exit 4; }
    tries=$(jq '[.data.repair[].tries // 0] | max // 0' "$repair_json")  # the gate is per FAIL: <= 2 tries each
    repair_count=$(jq '.data.repair | length' "$repair_json")
    [ "$tries" -le "$MAX_TRIES" ] || MAX_TRIES=$tries
    accepted=$(jq '[.data.repair[] | select(.accepted == true)] | length' "$repair_json")
    reason=$(jq -r '[.data.repair[].reason // ""] | join("; ")' "$repair_json")
    result=REFUSED
    if [ "$repair_count" -eq 0 ]; then
        result=NO_RESULT
        reason='repair returned no fit records; OpenSCAD render or fit validation did not produce a repair candidate'
    fi
    if [ "$class" = fixable ]; then FIXABLE=$((FIXABLE + 1)); fi
    if [ "$class" != fixable ]; then
        NEG_TOTAL=$((NEG_TOTAL + 1))
        case $class in
            not_repairable_protected) case $reason in *protected*) result=NEGATIVE_OK; NEG_OK=$((NEG_OK + 1));; esac ;;
            not_repairable_no_range) case $reason in *'no allowed range'*) result=NEGATIVE_OK; NEG_OK=$((NEG_OK + 1));; esac ;;
            fix_breaks_other_check) case $reason in *rejected:*) result=NEGATIVE_OK; NEG_OK=$((NEG_OK + 1));; esac ;;
        esac
    fi
    if [ "$accepted" -gt 0 ]; then
        to=$(jq -r '[.data.repair[] | select(.accepted == true)][0].to' "$repair_json")
        verify=$TMP/$id-verify; cp -R "$repair_dir" "$verify" || exit 4
        if [ "$SELFTEST" = 1 ]; then
            SELFTEST_PROPOSALS=$((SELFTEST_PROPOSALS + 1))
            to=$bad
        fi
        seed_value "$verify/params.scad" "$param" "$to" || exit 4
        validate_json=$TMP/$id-validate.json
        (cd "$verify" && "$BIN" validate --all --result-json "$validate_json" >/dev/null 2>&1)
        vrc=$?
        if [ -s "$validate_json" ] && jq -e --slurpfile before "$base.json" '(.records | all(.verdict != "FAIL")) and ([.records[] | {check, verdict}] as $after | $before[0].records as $b | all($after[]; . as $a | ([ $b[] | select(.check == $a.check) | .verdict ] | map(if . == "PASS" then 0 elif . == "ADVISORY" then 1 elif . == "SKIP" then 2 elif . == "INCONCLUSIVE" then 3 else 4 end) | max // 0) >= (if $a.verdict == "PASS" then 0 elif $a.verdict == "ADVISORY" then 1 elif $a.verdict == "SKIP" then 2 elif $a.verdict == "INCONCLUSIVE" then 3 else 4 end)))' "$validate_json" >/dev/null; then
            if [ "$class" = fixable ]; then
                result=FIXED; FIXED=$((FIXED + 1))
            else
                result=WRONG_NEGATIVE
            fi
        else
            result=REGRESSION; REGRESSIONS=$((REGRESSIONS + 1))
            [ "$SELFTEST" = 1 ] && SELFTEST_CAUGHT=$((SELFTEST_CAUGHT + 1))
        fi
        baseline_rc=$(cat "$base.rc")
        [ "$vrc" -eq "$baseline_rc" ] || { result=REGRESSION; REGRESSIONS=$((REGRESSIONS + 1)); }
    fi
    printf '%-24s %-34s %-20s tries=%s %s\n' "$id" "$class" "$result" "$tries" "$reason"
    printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$id" "$class" "$result" "$tries" "$bad" "$reason" >> "$ROWS"
done < "$HERE/cases.tsv"
if [ "$BASELINE_ONLY" = 1 ]; then
    [ "$BASELINE_FAILURE" -eq 0 ] && exit 0
    exit 3
fi
RATE=0
[ "$FIXABLE" -eq 0 ] || RATE=$((100 * FIXED / FIXABLE))
printf 'REPAIR_BENCH fixable=%s fixed=%s rate=%s%% max_tries=%s regressions=%s negatives_ok=%s/%s\n' "$FIXABLE" "$FIXED" "$RATE" "$MAX_TRIES" "$REGRESSIONS" "$NEG_OK" "$NEG_TOTAL"
if [ "$SELFTEST" = 1 ]; then
    printf 'REPAIR_BENCH_SELFTEST proposals=%s caught_by_fresh_validate=%s\n' "$SELFTEST_PROPOSALS" "$SELFTEST_CAUGHT"
fi
DATE=$(date +%Y-%m-%d)
COMMIT=$(git -C "$REPO" rev-parse --short HEAD 2>/dev/null || echo unknown)
OPENSCAD=$(openscad --version 2>&1 | head -n 1 || echo unavailable)
NO_RESULT=$(awk -F '\t' '$3 == "NO_RESULT" { n++ } END { print n + 0 }' "$ROWS")
{
    LABEL=Measured
    [ "$NO_RESULT" -eq 0 ] || LABEL=Attempted
    printf '# Repair benchmark results\n\n%s: %s  Commit: `%s`  OpenSCAD: `%s`\n\n' "$LABEL" "$DATE" "$COMMIT" "$OPENSCAD"
    if [ "$NO_RESULT" -gt 0 ]; then
        printf 'OpenSCAD did not produce renderable fit records for %s/%s cases. The displayed 0/%s is not a measured repair rate; the gate remains unverified.\n\n' "$NO_RESULT" "$(wc -l < "$ROWS" | tr -d ' ')" "$FIXABLE"
    fi
    printf '| Case | Class | Result | Tries | Seed | Detail |\n|---|---|---:|---:|---:|---|\n'
    awk -F '\t' '{gsub(/\|/, "\\|", $6); printf "| %s | %s | %s | %s | %s | %s |\n", $1,$2,$3,$4,$5,$6}' "$ROWS"
    printf '\n`REPAIR_BENCH fixable=%s fixed=%s rate=%s%% max_tries=%s regressions=%s negatives_ok=%s/%s`\n' "$FIXABLE" "$FIXED" "$RATE" "$MAX_TRIES" "$REGRESSIONS" "$NEG_OK" "$NEG_TOTAL"
} > "$HERE/RESULTS.md"
if [ "$SELFTEST" = 1 ]; then
    if [ "$SELFTEST_PROPOSALS" -gt 0 ] && [ "$SELFTEST_CAUGHT" -eq "$SELFTEST_PROPOSALS" ]; then
        exit 3
    fi
    exit 1
fi
if [ "$RATE" -ge 80 ] && [ "$MAX_TRIES" -le 2 ] && [ "$REGRESSIONS" -eq 0 ] && [ "$NEG_OK" -eq "$NEG_TOTAL" ]; then
    exit 0
fi
exit 3
