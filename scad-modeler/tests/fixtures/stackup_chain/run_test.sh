#!/usr/bin/env bash
# P45 (2026-11-29): 1D tolerance stack-up, worst case and RSS (ASME Y14.5 / Drake). Hand-computed references:
#  axial: housing +40.30, bearing -10, spacer -20, bearing -10 -> nominal gap 0.30.
#    each +-0.15: sum t 0.60 -> worst -0.30 (FAIL), max 0.90; RSS sqrt(4 * 0.0225) = 0.30 -> 0.00.
#    each +-0.10: worst 0.30 - 0.40 = -0.10, RSS 0.30 - 0.20 = 0.10 -> method rss: WARN (worst < min), method worst: FAIL.
#  radial ISO 286 at 20 mm: hole H7 (0/+21 um) minus shaft g6 (-20/-7 um): mid 20.0105 - 19.9865 = 0.0240,
#    t 0.0105 + 0.0065 = 0.0170 -> min 0.007, max 0.041 (= the ISO H7/g6 clearance range at 20 mm).
#  asym: a 10 +0.15/+0.35 (mid 10.25, t 0.10), b 10 +-0.10 -> mid 0.250, worst 0.050 .. 0.450.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
C="check-stackup"
ax() { printf '{"name": "%s", "method": "%s", "min_gap_mm": 0%s, "links": [{"name": "housing", "nominal_mm": 40.30, "sign": 1, "tol_mm": %s}, {"name": "bearing_a", "nominal_mm": 10, "sign": -1, "tol_mm": %s}, {"name": "spacer", "nominal_mm": 20, "sign": -1, "tol_mm": %s}, {"name": "bearing_b", "nominal_mm": 10, "sign": -1, "tol_mm": %s}]}' "$1" "$2" "$3" "$4" "$4" "$4" "$4"; }
cat > "$t/stackup.json" <<J
{"chains": [
 $(ax axial_tight worst '' 0.15),
 $(ax axial_rss rss '' 0.10),
 $(ax axial_rss_as_worst worst '' 0.10),
 $(ax axial_loose worst ', "max_gap_mm": 0.8' 0.05),
 $(ax axial_backlash worst ', "max_gap_mm": 0.8' 0.15),
 {"name": "bore_fit", "min_gap_mm": 0.005, "links": [{"name": "bore", "nominal_mm": 20, "sign": 1, "iso": "H7"},
   {"name": "shaft", "nominal_mm": 20, "sign": -1, "iso": "g6"}]},
 {"name": "asym", "links": [{"name": "a", "nominal_mm": 10, "sign": 1, "dev_mm": [0.15, 0.35]},
   {"name": "b", "nominal_mm": 10, "sign": -1, "dev_mm": [-0.1, 0.1]}]}
]}
J
o=$("$SCAD_CHECK_BIN" "$C" --project-dir "$t" 2>&1); r=$?
[ "$r" -eq 3 ] || { echo "expected exit 3, got $r"; echo "$o"; exit 1; }
want=("FAIL chain axial_tight: mid 0.300, worst -0.300 .. 0.900, RSS 0.000 .. 0.600 (min 0, worst case)"
      "gap -0.300 < min 0"
      "WARN chain axial_rss: mid 0.300, worst -0.100 .. 0.700, RSS 0.100 .. 0.500 (min 0, rss)"
      "FAIL chain axial_rss_as_worst: mid 0.300, worst -0.100"
      "OK   chain axial_loose: mid 0.300, worst 0.100 .. 0.500"
      "FAIL chain axial_backlash:" "gap 0.900 > max 0.8"
      "OK   chain bore_fit: mid 0.024, worst 0.007 .. 0.041"
      "OK   chain asym: mid 0.250, worst 0.050 .. 0.450"
      "STACKUP: 7 chain(s), 3 failure(s)")
for w in "${want[@]}"; do grep -qF <<< "$o" "$w" || { echo "missing: $w"; echo "$o"; exit 1; }; done
# no stackup.json: nothing to check (exit 2, SKIP), never a pass that hides a chain
o=$("$SCAD_CHECK_BIN" "$C" --project-dir "$t/none" 2>&1); r=$?
[ "$r" -eq 2 ] && grep -q '^SKIP' <<< "$o" || { echo "no file: expected exit 2 + SKIP, got $r: $o"; exit 1; }
# usage errors: exit 4
bad() {
    case "$1" in
        notol) printf '%s\n' '{"chains":[{"name":"bad","links":[{"name":"a","nominal_mm":10,"sign":1}]}]}' ;;
        sign) printf '%s\n' '{"chains":[{"name":"bad","links":[{"name":"a","nominal_mm":10,"sign":2,"tol_mm":0.1}]}]}' ;;
        iso) printf '%s\n' '{"chains":[{"name":"bad","links":[{"name":"a","nominal_mm":10,"sign":1,"iso":"Z9"}]}]}' ;;
        two) printf '%s\n' '{"chains":[{"name":"bad","links":[{"name":"a","nominal_mm":10,"sign":1,"tol_mm":0.1,"dev_mm":[0,1]}]}]}' ;;
    esac > "$t/stackup.json.bad"
    "$SCAD_CHECK_BIN" "$C" --project-dir "$t" --stackup stackup.json.bad >/dev/null 2>&1; echo $?
}
for k in notol sign iso two; do r=$(bad $k); [ "$r" -eq 4 ] || { echo "$k: expected exit 4, got $r"; exit 1; }; done
[ -n "${SCAD_MUTANT_INNER:-}" ] && exit 0
# wired: validate_scad.sh --all runs it and says FAIL for a chain that can bind
mkdir -p "$t/v/parts"; printf '%s\n' '$fa = 2; $fs = 0.3;' > "$t/v/params.scad"; printf 'cube([10, 10, 10]);\n' > "$t/v/parts/box.scad"
echo '{"chains": [{"name": "c", "links": [{"name": "a", "nominal_mm": 10, "sign": 1, "tol_mm": 0.2}, {"name": "b", "nominal_mm": 10, "sign": -1, "tol_mm": 0.2}]}]}' > "$t/v/stackup.json"
o=$(cd "$t/v" && "$SCAD_CHECK_BIN" validate --all 2>&1)
grep -q 'CHECK_RESULT stackup=FAIL' <<< "$o" || { echo "validate: stackup.json not checked:"; grep -E 'CHECK_RESULT|chain' <<< "$o"; exit 1; }
exit 0
