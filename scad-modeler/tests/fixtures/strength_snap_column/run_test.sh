#!/usr/bin/env bash
# P43 snap-fit cantilever + P44 column buckling (2026-11-29). AC: docs/superpowers/specs/2026-11-29-p43-p44-snap-column-ac.md
# Hand-computed references (Bayer "Snap-Fit Joints for Plastics"; Shigley ch. 4):
#  snap y 1.2, h 1.5, b 5, E 2000: eps = 1.5 y h / L^2 -> L 15: 0.0120, L 8: 0.0422, L 13.5: 0.01481;
#    P = b h^2 E eps / (6 L) = 3.00 N at L 15; mate a 30 deg, mu 0.3: 3.00 * 0.87735 / 0.82679 = 3.18 N.
#    upright (beam along print_up), PETG Z/X-Y 36/43: allow 0.017 * 36/43 = 0.01423 < 0.01481 -> FAIL.
#  column 4x4 PLA (Z 28) along Z, E 3500: I 21.33, A 16, r 1.155, lambda_c = sqrt(2 pi^2 E / 28) = 49.7.
#    L 120 K 1: lambda 103.9 -> Euler pi^2 E I / L^2 = 51.2 N; K 0.5: 204.7 N; L 20: lambda 17.3 -> Johnson
#    A (sy - sy^2 lambda^2 / (4 pi^2 E)) = 420.8 N. 4x8 strut: I_min 8*4^3/12 = 42.67 -> 102.4 N (I_max would give 409.4).
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT; mkdir -p "$t/build/positioned"
C="check-strength"
OPENSCAD=${OPENSCAD:-openscad}
for spec in 'strut_long 4 4 120' 'strut_short 4 4 20' 'strut_rect 4 8 120' 'strut_cut 4 4 50'; do
    set -- $spec
    printf 'translate([-2,-%s,0]) cube([4, %s, %s]);\n' "$(( $3 / 2 ))" "$3" "$4" > "$t/$1.scad"
    "$OPENSCAD" -o "$t/build/positioned/$1.stl" "$t/$1.scad" >/dev/null 2>&1 || exit 1
done
S='"length_mm": %s, "thickness_mm": 1.5, "width_mm": 5, "deflection_mm": 1.2, "E_mpa": 2000'
snap() { printf '{"name": "%s", "type": "snap", '"$S"'%s}' "$1" "$2" "$3"; }
col() { printf '{"name": "%s", "type": "column", "part": "%s", "from": [0,0,0], "to": [0,0,%s], "force_N": %s, "K": %s, "E_mpa": 3500, "material": "PLA Basic", "safety": 1}' "$1" "$2" "$3" "$4" "$5"; }
cat > "$t/loads.json" <<J
{"cases": [
 $(snap snap_ok 15 ', "max_strain": 0.02, "lead_angle_deg": 30, "friction": 0.3'),
 $(snap snap_short 8 ', "max_strain": 0.02'),
 $(snap snap_hard 15 ', "max_strain": 0.02, "lead_angle_deg": 30, "friction": 0.3, "max_mate_force_N": 3'),
 $(snap snap_nodata 15 ''),
 $(snap snap_flat 13.5 ', "max_strain": 0.017, "material": "PETG Basic", "beam_axis": [1,0,0]'),
 $(snap snap_upright 13.5 ', "max_strain": 0.017, "material": "PETG Basic", "beam_axis": [0,0,1]'),
 $(col col_fail strut_long 120 60 1),
 $(col col_ok strut_long 120 40 1),
 $(col col_fixed strut_long 120 150 0.5),
 $(col col_johnson strut_short 20 400 1),
 $(col col_gap strut_cut 120 10 1),
 $(col col_rect strut_rect 120 150 1)
]}
J
o=$("$SCAD_CHECK_BIN" "$C" --project-dir "$t" 2>&1); r=$?
[ "$r" -eq 3 ] || { echo "expected exit 3, got $r"; echo "$o"; exit 1; }
want=("OK   snap snap_ok: strain 0.0120 (allow 0.0200), force 3.00 N, mate 3.18 N"
      "FAIL snap snap_short: strain 0.0422 (allow 0.0200)" "strain 0.0422 > 0.0200"
      "FAIL snap snap_hard:" "mate force 3.18 N > max_mate_force_N 3"
      "WARN snap snap_nodata: strain 0.0120 (not judged: no max_strain)"
      "OK   snap snap_flat: strain 0.0148 (allow 0.0170)"
      "FAIL snap snap_upright: strain 0.0148 (allow 0.0142, Z: bends across layers)"
      "FAIL column col_fail on strut_long: L 120.0, I_min 21.33 mm4, A 16.00 mm2, lambda 103.9 (crit 49.7), Euler P 51.2 N, allow 51.2 N, force 60 N"
      "OK   column col_ok on strut_long:" 
      "OK   column col_fixed on strut_long: L 120.0, I_min 21.33 mm4, A 16.00 mm2, lambda 52.0 (crit 49.7), Euler P 204.7 N"
      "OK   column col_johnson on strut_short: L 20.0, I_min 21.33 mm4, A 16.00 mm2, lambda 17.3 (crit 49.7), Johnson P 420.8 N"
      "FAIL column col_gap on strut_cut:" "no material"
      "FAIL column col_rect on strut_rect: L 120.0, I_min 42.67 mm4, A 32.00 mm2, lambda 103.9 (crit 49.7), Euler P 102.4 N"
      "STRENGTH: 0 insert(s), 12 load case(s), 6 failure(s)")
for w in "${want[@]}"; do grep -qF <<< "$o" "$w" || { echo "missing: $w"; echo "$o"; exit 1; }; done
grep -q <<< "$o" "solid section assumed" || { echo "column must print the solid-section assumption"; echo "$o"; exit 1; }
# usage errors are exit 4, never a pass
bad() {
    case "$1" in
        s_h) printf '%s\n' '{"cases":[{"name":"bad","type":"snap","length_mm":15,"thickness_mm":0,"width_mm":5,"deflection_mm":1.2,"E_mpa":2000,"max_strain":0.02}]}' ;;
        s_mu) printf '%s\n' '{"cases":[{"name":"bad","type":"snap","length_mm":15,"thickness_mm":1.5,"width_mm":5,"deflection_mm":1.2,"E_mpa":2000,"max_strain":0.02,"lead_angle_deg":30}]}' ;;
        c_k) printf '%s\n' '{"cases":[{"name":"bad","type":"column","part":"strut_long","from":[0,0,0],"to":[0,0,120],"force_N":60,"K":0,"E_mpa":3500,"material":"PLA Basic","safety":1}]}' ;;
        c_f) printf '%s\n' '{"cases":[{"name":"bad","type":"column","part":"strut_long","from":[0,0,0],"to":[0,0,120],"force_N":-5,"K":1,"E_mpa":3500,"material":"PLA Basic","safety":1}]}' ;;
        c_nan) printf '%s\n' '{"cases":[{"name":"bad","type":"column","part":"strut_long","from":[0,0,0],"to":[0,0,120],"force_N":60,"K":1,"E_mpa":3500,"material":"PLA Basic","safety":"NaN"}]}' ;;
        c_s0) printf '%s\n' '{"cases":[{"name":"bad","type":"column","part":"strut_long","from":[0,0,0],"to":[0,0,120],"force_N":60,"K":1,"E_mpa":3500,"material":"PLA Basic","safety":0}]}' ;;
    esac > "$t/loads.json.bad"
    "$SCAD_CHECK_BIN" "$C" --project-dir "$t" --loads loads.json.bad >/dev/null 2>&1; echo $?
}
for k in s_h s_mu c_k c_f c_nan c_s0; do r=$(bad $k); [ "$r" -eq 4 ] || { echo "$k: expected exit 4, got $r"; exit 1; }; done
exit 0
