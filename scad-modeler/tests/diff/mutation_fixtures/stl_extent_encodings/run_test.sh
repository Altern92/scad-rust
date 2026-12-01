#!/usr/bin/env bash
set -euo pipefail
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
cli="$SCAD_MODELER_SCRIPTS/stl_extent.py"
printf 'solid block\nfacet normal 0 0 0\nvertex -1 1 0\nvertex 2 0 3\nvertex 0 4 -2\n' > a.stl
python3 - <<'FIXTURE'
import struct
from pathlib import Path

header = b"solid".ljust(80, b"\0") + struct.pack("<I", 1)
triangle = struct.pack("<12fH", 0, 0, 0, -1, 1, 0, 2, 0, 3, 0, 4, -2, 0)
Path("b.stl").write_bytes(header + triangle)
Path("broken.stl").write_bytes(header)
FIXTURE
test "$(python3 "$cli" a.stl)" = "3.000000 4.000000 5.000000"
test "$(python3 "$cli" b.stl)" = "3.000000 4.000000 5.000000"
if python3 "$cli" broken.stl; then
    echo "truncated STL passed" >&2
    exit 1
fi
