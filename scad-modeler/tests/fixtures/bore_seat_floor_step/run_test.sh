#!/bin/sh
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-scad-check}

# expect <label> <rc> <pattern> <bores.json> <part.stl>
expect() {
    if out=$("$SCAD_CHECK_BIN" check-bore-reachability --bores "$here/$4" "$here/$5" 2>&1); then
        rc=0
    else
        rc=$?
    fi
    [ "$rc" -eq "$2" ] || { echo "$1: expected exit $2, got $rc" >&2; echo "$out" >&2; exit 1; }
    case "$out" in $3) ;;
        *) echo "$1: expected output matching $3" >&2; echo "$out" >&2; exit 1;;
    esac
}

# Seat end exactly on the Ø22 seat floor above a Ø8 hole, Ø12 entrance:
# the seat must be inferred as Ø22 (not the Ø8 hole below), so it is BLOCKED.
expect "end on seat floor" 3 '*inferred 21.97 mm*BLOCKED:*narrow_entry.stl*' floor.json narrow_entry.stl
expect "end inside seat" 3 '*inferred 21.97 mm*BLOCKED:*narrow_entry.stl*' inside.json narrow_entry.stl
# End 0.3 mm below the step into the seat: two very different walls -> not a PASS.
expect "end just under a step" 5 '*INCONCLUSIVE:*declare "diameter"*' shallow_step.json shallow_step.stl
# Control: Ø22 entrance all the way, same floor end -> clear.
expect "open entrance control" 0 '*inferred 21.97 mm*OK: 1 declared bore(s) clear*' open_floor.json open_entry.stl
echo "bore_seat_floor_step: seat on a step is inferred at the seat, ambiguity is inconclusive"
