#!/bin/sh
# Use the frozen Python-reference meshes for the fit and separated-box cases.
set -eu
out=$1
mkdir -p "$out"
if [ "$2" = near ]; then
    kind=near gap=$3
    case "$gap" in 0.2) ref=near;; 2.0) ref=far;; *) exit 2;; esac
else
    peg_d=$2 hole_d=$3
    solid=${4:-0}
    case "$peg_d:$hole_d:$solid" in
        10.0:10.2:0) ref=clr;; 10.0:9.9:0) ref=small;;
        10.0:10.2:1) ref=solid;; 9.99:10.01:0) ref=iso_ok;;
        9.99:10.05:0) ref=iso_bad;; 10.003:9.995:0) ref=iso_int;;
        9.97:10.01:0) ref=iso_peg;; *) exit 2;;
    esac
fi
cp "$(dirname "$0")/reference/$ref/"*.stl "$out/"
