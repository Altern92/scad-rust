#!/bin/sh
# A 2 mm vent is too small to drain; a 4 mm vent clears the same cavity.
set -u
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-scad-check}
out=
run_case() {
    label=$1 expected=$2 stl=$3 process=$4
    bed_args=
    if [ "$process" = fdm ]; then
        bed_args='--bed 100 100 100'
    fi
    # shellcheck disable=SC2086
    out=$("$SCAD_CHECK_BIN" check-printability --stl "$here/$stl" --process "$process" --overhang-deg 90 --wall-samples 1 --min-wall 0 $bed_args 2>&1)
    rc=$?
    if [ "$rc" -ne "$expected" ]; then
        echo "FAIL printability_small_vent: $label expected exit $expected, got $rc" >&2
        echo "$out" >&2
        exit 1
    fi
    case "$label" in
        defect*) echo "$out" | grep -q 'without a path for a 3.5 mm drain' || {
            echo "FAIL printability_small_vent: $label lacked trapped-volume report" >&2
            echo "$out" >&2
            exit 1
        } ;;
        control*) echo "$out" | grep -q '^OK:' || {
            echo "FAIL printability_small_vent: $label lacked PASS" >&2
            echo "$out" >&2
            exit 1
        } ;;
    esac
}
for process in fdm sla sls; do
    expected=0
    [ "$process" = fdm ] || expected=3
    run_case "defect-$process" "$expected" vent_2mm.stl "$process"
    run_case "control-$process" 0 vent_4mm.stl "$process"
done
echo 'printability_small_vent: narrow vent trapped; 4 mm control passes for fdm/sla/sls'
