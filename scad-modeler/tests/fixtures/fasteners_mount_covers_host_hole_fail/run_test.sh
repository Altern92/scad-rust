#!/usr/bin/env bash
# P20b (2026-11-14): the leg is screwed down correctly and clears the BK12 heads, but its flat
# face covers an M5 hole in the plate that no declared fastener uses (Big_CNC: the Z mount leg
# was drawn over the plate's existing holes). An undeclared host hole under a mounted part
# must FAIL with its position, unless the mount lists it in "covered_ok".
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
sh "$here/../fasteners_mount/make_stls.sh" "$t" 1 1 1 || exit 1
o=$("$SCAD_CHECK_BIN" check-fasteners --fasteners "$here/../fasteners_mount/fasteners_full.json" "$t"/*.stl 2>&1); r=$?
[ "$r" -eq 3 ] || { echo "expected exit 3, got $r"; echo "$o"; exit 1; }
echo "$o" | grep -Eq "mount leg -> plate: covers host hole at \((29\.9|30\.0|30\.1), (19\.9|20\.0|20\.1)," || { echo "no covered-hole FAIL at (30, 20)"; echo "$o"; exit 1; }
cat > "$t/ok.json" <<'JSON'
{"mounts":[{"part":"leg","on":"plate","covered_ok":[[30,20,10]]}],"fasteners":[{"name":"BK12 bolt 1","installed_before":["leg"],"start":[15,10,10],"axis":[0,0,-1],"d":4,"length":8,"head_d":8.5,"head_h":5,"into":"plate","drive_type":"hex_key"},{"name":"BK12 bolt 2","installed_before":["leg"],"start":[15,30,10],"axis":[0,0,-1],"d":4,"length":8,"head_d":8.5,"head_h":5,"into":"plate","drive_type":"hex_key"},{"name":"leg M5 1","start":[45,10,20],"axis":[0,0,-1],"d":5,"length":16,"head_d":8.5,"head_h":5,"into":"plate","thread_from":10,"drive_type":"hex_key"},{"name":"leg M5 2","start":[45,30,20],"axis":[0,0,-1],"d":5,"length":16,"head_d":8.5,"head_h":5,"into":"plate","thread_from":10,"drive_type":"hex_key"}]}
JSON
o2=$("$SCAD_CHECK_BIN" check-fasteners --fasteners "$t/ok.json" "$t"/*.stl 2>&1); r2=$?
[ "$r2" -eq 0 ] || { echo "covered_ok listed: expected exit 0, got $r2"; echo "$o2"; exit 1; }
exit 0
