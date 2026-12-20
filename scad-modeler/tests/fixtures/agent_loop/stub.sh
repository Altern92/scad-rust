#!/bin/sh
set -eu
count=0
[ ! -f "$STUB_COUNT_FILE" ] || count=$(cat "$STUB_COUNT_FILE")
count=$((count + 1))
printf '%s\n' "$count" > "$STUB_COUNT_FILE"
request=$(cat)
mkdir -p "$STUB_REQUEST_DIR"
printf '%s\n' "$request" > "$STUB_REQUEST_DIR/$count.json"
if [ "$count" -eq 1 ]; then diameter=99; else diameter=8; fi
code="// NO_BBOX: minimal fit example checks the mating fit only
// NO_THROUGH_HOLES_CHECK: minimal fit example checks the mating fit only
// NO_RETENTION: cylindrical test pin is retained by the declared fit
include <../params.scad>
module peg() { cylinder(d=$diameter, h=12, \$fn=128); }
peg();"
fence='```openscad'
content=$(printf '%s\n%s\n%s' "$fence" "$code" '```')
jq -n --arg content "$content" '{choices:[{message:{content:$content}}],usage:{total_tokens:17}}'
