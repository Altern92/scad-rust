#!/bin/sh
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd -P)
EXPECTED='openscad-cad openscad-organic scad-modeler'
ACTUAL=$(sed -n '/"skills"/p' "$ROOT/.claude-plugin/plugin.json" | tr ',' '\n' | sed -n 's/.*"\.\/\([^"]*\)".*/\1/p' | sort | tr '\n' ' ' | sed 's/ $//')
[ "$ACTUAL" = "$EXPECTED" ] || { echo "distribution check failed: plugin skill paths mismatch: $ACTUAL" >&2; exit 1; }
for name in openscad-cad scad-modeler openscad-organic; do
  [ -f "$ROOT/$name/SKILL.md" ] || { echo "distribution check failed: missing $name/SKILL.md" >&2; exit 1; }
  grep -Eq "^name:[[:space:]]*$name[[:space:]]*$" "$ROOT/$name/SKILL.md" || { echo "distribution check failed: invalid frontmatter in $name/SKILL.md" >&2; exit 1; }
done
organic="$ROOT/openscad-organic"
for rel in examples/hull_figure.scad examples/swept_limb.scad references/organic-patterns.scad references/miniature-tolerances.md tests/check_examples.sh; do
  [ -f "$organic/$rel" ] || { echo "distribution check failed: missing organic example asset $rel" >&2; exit 1; }
done
grep -Eq '^[[:space:]]*[{[]' "$ROOT/INCIDENTS.json" || { echo "distribution check failed: INCIDENTS.json must be JSON" >&2; exit 1; }
echo 'OK: plugin metadata, three skill manifests, organic examples, and shared log'
