#!/bin/sh
# openscad-cad and scad-modeler must stay manual-only (/command), never auto-invoked by the model.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/../../../.." && pwd)
fail=0
for s in openscad-cad scad-modeler; do
    sed -n '/^---$/,/^---$/p' "$root/$s/SKILL.md" | grep -qx 'disable-model-invocation: true' \
        || { echo "skills_manual_only: $s/SKILL.md lost disable-model-invocation: true" >&2; fail=1; }
done
[ "$fail" -eq 0 ] && echo "skills_manual_only: openscad-cad and scad-modeler are manual-only"
exit "$fail"
