#!/usr/bin/env bash
set -euo pipefail
G="$SCAD_MODELER_SCRIPTS/bore_candidates.py"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
cat > "$tmp/taper.scad" <<'SCAD'
difference() {
  cube([10, 10, 10]);
  translate([5, 5, 0]) cylinder(h=10, r1=1, r2=2);
}
SCAD
python3 "$G" --scad "$tmp/taper.scad" > "$tmp/candidates.json"
python3 - "$tmp/candidates.json" <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as source:
    try:
        candidates = json.load(source)
    except json.JSONDecodeError as error:
        print(f"FAIL: expected a JSON array: {error}", file=sys.stderr)
        raise SystemExit(1)
if not isinstance(candidates, list) or candidates:
    print(f"FAIL: tapered cutters must be skipped, got {candidates!r}", file=sys.stderr)
    raise SystemExit(1)
PY
