#!/bin/sh
set -eu
SKILL=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd -P)
ROOT=$(CDPATH= cd -- "$SKILL/../.." && pwd -P)
BIN=${SCAD_CHECK_BIN:-"$ROOT/scad-modeler/bin/scad-check"}
OPENSCAD=${OPENSCAD:-openscad}
command -v "$OPENSCAD" >/dev/null 2>&1 || { echo 'OpenSCAD is required' >&2; exit 5; }
[ -x "$BIN" ] || { echo "scad-check executable not found: $BIN" >&2; exit 5; }
WORK=$(mktemp -d "${TMPDIR:-/tmp}/organic-examples.XXXXXX")
trap 'rm -rf "$WORK"' EXIT HUP INT TERM
render() { source=$1; dest=$2; shift 2; "$OPENSCAD" --backend=Manifold --export-format binstl "$@" -o "$dest" "$source"; }
for spec in 'hull_figure HEAD_Z=15' 'swept_limb D1=10'; do
  set -- $spec
  name=$1; define=$2; source="$SKILL/examples/$name.scad"; stl="$WORK/$name.stl"
  render "$source" "$stl"
  "$BIN" check-proportions --scad "$source" --stl "$stl"
  render "$source" "$stl" -D "$define"
  if "$BIN" check-proportions --scad "$source" --stl "$stl"; then
    echo "expected $name negative control to fail" >&2; exit 1
  else
    code=$?; [ "$code" -eq 3 ] || exit "$code"
  fi
done
cat >"$WORK/snap.scad" <<EOF
use <$SKILL/references/organic-patterns.scad>
snap_base();
EOF
render "$WORK/snap.scad" "$WORK/snap.stl"
echo 'PASS: snap base rendered'
