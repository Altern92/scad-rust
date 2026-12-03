#!/usr/bin/env bash
# P21 (INC-2026-11-13-05: a Z drive outside the bbox-defined moving group was silently treated
# as static and the sweep reported a false 1.2 mm). With a "static" list declared, an STL that
# no driver and no static entry names must FAIL before any sweep, naming the part.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
sh "$here/../motion_groups/make_stls.sh" "$t" out tray || exit 1
o=$("$SCAD_CHECK_BIN" motion-sweep --joints "$here/../motion_groups/joints_ok.json" "$t"/*.stl 2>&1); r=$?
[ "$r" -eq 3 ] || { echo "expected exit 3, got $r"; echo "$o"; exit 1; }
grep -q <<< "$o" "unassigned.*cable_tray" || { echo "report does not name cable_tray as unassigned"; echo "$o"; exit 1; }
grep -q <<< "$o" "Sweeping" && { echo "sweep ran despite an unassigned part"; echo "$o"; exit 1; }
exit 0
