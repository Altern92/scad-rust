#!/bin/sh
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-scad-check}

# expect <name> <rc> <pattern>: check-attachment on <name>.json + <name>.stl
expect() {
    if out=$("$SCAD_CHECK_BIN" check-attachment --attachments "$here/$1.json" "$here/$1.stl" 2>&1); then
        rc=0
    else
        rc=$?
    fi
    [ "$rc" -eq "$2" ] || { echo "$1: expected exit $2, got $rc" >&2; echo "$out" >&2; exit 1; }
    case "$out" in $3) ;;
        *) echo "$1: expected output matching $3" >&2; echo "$out" >&2; exit 1;;
    esac
}

plain='*only plain block material within 5 mm*'
# 40x40x6 slab with a far 45-degree corner notch, point in plain material.
expect flat_notch 3 "$plain"
expect tilted_notch 3 "$plain"            # same slab tilted 30 deg about X
expect zturned_notch 3 "$plain"           # same slab turned 30 deg about Z
expect tilted_block_notch 3 "$plain"      # tilted block, point deep inside
expect tilted_plain 3 '*bare block*'    # tilted plain slab
expect tilted_ortho_notch 3 '*bare block*'  # tilted slab, orthogonal notch
# Control: tilted notched slab with a real boss at the point still PASSes.
expect tilted_boss 0 '*OK: all 1 declared attachment point(s)*'
echo "attachment_tilted_notch: plain material is rejected in any orientation, a real boss passes"
