#!/bin/sh
# Hidden planted-defect benchmark (AC-R30.3): run it, print aggregate counts only. See bench/hidden/README.md.
# Never prints or records a case name, gate or validator output: the coding agent must not learn the cases.
set -u

HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO=$(CDPATH= cd -- "$HERE/../.." && pwd)
VALIDATOR=${VALIDATOR:-$REPO/scad-modeler/scripts/validate_scad.sh}
BIN=${SCAD_CHECK_BIN:-scad-check}
# The owner's machine; other machines pass --dir or HIDDEN_BENCH_DIR.
DIR=${HIDDEN_BENCH_DIR:-/Volumes/SSD_1TB/Github/sealed-cases}
RECORD=
CHECK=
SELFTEST=0
usage() { echo 'usage: run.sh [--dir DIR] [--record [FILE]] | --check-release TAG [--record FILE] | --selftest' >&2; exit 4; }
while [ "$#" -gt 0 ]; do
    case $1 in
        --dir) shift; [ "$#" -gt 0 ] || usage; DIR=$1 ;;
        --record) RECORD=$HERE/last-run.txt; case ${2:-} in ''|--*) ;; *) shift; RECORD=$1 ;; esac ;;
        --check-release) shift; [ "$#" -gt 0 ] || usage; CHECK=$1 ;;
        --selftest) SELFTEST=1 ;;
        *) usage ;;
    esac
    shift
done

# check_release TAG FILE: 0 only if FILE records a run with the scad-check version being released.
check_release() {
    [ -f "$2" ] || { echo "AC-R30.3: no hidden benchmark record: run bench/hidden/run.sh --record before tagging" >&2; return 1; }
    want=${1#v}
    have=$(sed -n 's/^scad_check_version=//p' "$2")
    case " $have " in *" $want "*) return 0 ;; esac
    echo "AC-R30.3: hidden benchmark record is for '$have', not $1: rerun bench/hidden/run.sh --record" >&2
    return 1
}

# score DIR: reads DIR/expected.tsv (name<TAB>kind<TAB>gate<TAB>status<TAB>why) and prints counts.
score() {
    caught=0 other=0 missed=0 defects=0 controls=0 passed=0 alarms=0 errors=0
    tab=$(printf '\t')
    while IFS=$tab read -r name kind gate status _why; do
        case $name in ''|'#'*) continue ;; esac
        case $name in *[!A-Za-z0-9_.-]*|.|..) errors=$((errors + 1)); continue ;; esac
        [ -d "$1/cases/$name" ] || { errors=$((errors + 1)); continue; }
        work=$(mktemp -d) || { errors=$((errors + 1)); continue; }
        cp -R "$1/cases/$name" "$work/p"
        out=$(cd "$work/p" && SCAD_CHECK_BIN=$BIN "$VALIDATOR" --all 2>&1 </dev/null); rc=$?
        rm -rf "$work"
        case $rc in 1) rc=3 ;; 2) rc=5 ;; esac  # validate_scad.sh legacy codes; the CLI contract is 3/5
        case $kind in
            control)
                controls=$((controls + 1))
                if [ "$rc" -eq 0 ]; then passed=$((passed + 1)); else alarms=$((alarms + 1)); fi ;;
            defect)
                case $status in FAIL) want=3 ;; INCONCLUSIVE) want=5 ;; *) errors=$((errors + 1)); continue ;; esac
                defects=$((defects + 1))
                got=$(printf '%s\n' "$out" | sed -n "s/^CHECK_RESULT $gate=\([A-Z]*\)$/\1/p" | tail -n 1)
                if [ "$got" = "$status" ] && [ "$rc" -eq "$want" ]; then caught=$((caught + 1))
                elif [ "$rc" -ne 0 ]; then other=$((other + 1))
                else missed=$((missed + 1)); fi ;;
            *) errors=$((errors + 1)) ;;
        esac
    done <"$1/expected.tsv"
    echo "defects=$defects caught=$caught flagged_by_other_gate=$other missed=$missed controls=$controls controls_passed=$passed false_alarms=$alarms errors=$errors"
}

selftest() {
    t=$(mktemp -d) || exit 1
    trap 'rm -rf "$t"' EXIT
    # The stub validator reads the verdict the real one would compute from a file in the case.
    printf '#!/bin/sh\nread -r rc line < verdict\n[ "$line" = - ] || echo "$line"\nexit "$rc"\n' >"$t/validate.sh"
    chmod +x "$t/validate.sh"
    while IFS='|' read -r name kind gate status verdict; do
        mkdir -p "$t/cases/$name" && echo "$verdict" >"$t/cases/$name/verdict"
        printf '%s\t%s\t%s\t%s\twhy\n' "$name" "$kind" "$gate" "$status" >>"$t/expected.tsv"
    done <<'EOF'
caught|defect|collisions|FAIL|1 CHECK_RESULT collisions=FAIL
other_gate|defect|joints|FAIL|1 CHECK_RESULT render=FAIL
missed|defect|topology|INCONCLUSIVE|0 -
wrong_exit|defect|limits|INCONCLUSIVE|1 CHECK_RESULT limits=INCONCLUSIVE
ok|control|-|PASS|0 -
alarm|control|-|PASS|2 CHECK_RESULT strength=INCONCLUSIVE
EOF
    printf '../x\tcontrol\t-\tPASS\twhy\n' >>"$t/expected.tsv"
    got=$(VALIDATOR=$t/validate.sh; score "$t")
    want='defects=4 caught=1 flagged_by_other_gate=2 missed=1 controls=2 controls_passed=1 false_alarms=1 errors=1'
    [ "$got" = "$want" ] || { echo "selftest: got $got" >&2; exit 1; }
    ! check_release v2.0.0 "$t/none" 2>/dev/null || { echo 'selftest: missing record accepted' >&2; exit 1; }
    echo 'scad_check_version=scad-check 2.0.0' >"$t/rec"
    check_release v2.0.0 "$t/rec" || exit 1
    ! check_release v2.0.1 "$t/rec" 2>/dev/null || { echo 'selftest: stale record accepted' >&2; exit 1; }
    echo 'selftest ok'
}

if [ "$SELFTEST" -eq 1 ]; then selftest; exit 0; fi
if [ -n "$CHECK" ]; then
    check_release "$CHECK" "${RECORD:-$HERE/last-run.txt}" || exit 1
    echo "AC-R30.3: hidden benchmark was run with $CHECK"; exit 0
fi
[ -d "$DIR" ] || { echo 'hidden benchmark directory not found' >&2; exit 2; }
DIR=$(CDPATH= cd -- "$DIR" && pwd)
case $DIR/ in "$REPO"/*) echo 'the hidden benchmark must live outside the repository' >&2; exit 2 ;; esac
[ -f "$DIR/expected.tsv" ] || { echo 'hidden benchmark has no expected.tsv' >&2; exit 2; }
counts=$(score "$DIR")
echo "$counts"
if [ -n "$RECORD" ]; then
    {
        echo "date=$(date -u +%Y-%m-%d)"
        echo "commit=$(git -C "$REPO" rev-parse HEAD)"
        echo "scad_check_version=$("$BIN" --version 2>/dev/null)"
        echo "expected_sha256=$(shasum -a 256 "$DIR/expected.tsv" | cut -d' ' -f1)"
        echo "counts=$counts"
    } >"$RECORD"
fi
case $counts in *' errors=0') exit 0 ;; *) exit 2 ;; esac
