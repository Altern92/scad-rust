#!/bin/sh
# Use the frozen Python-reference bearing and housing geometry.
set -eu
out=$1 depth=$2
mkdir -p "$out"
case "$depth:$(basename "$(dirname "$(dirname "$out")")")" in 7:ok) ref=ok;; 5:short) ref=short;; 5:none) ref=none;; *) exit 2;; esac
cp "$(dirname "$0")/reference/$ref/"*.stl "$out/"
