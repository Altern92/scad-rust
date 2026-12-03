#!/usr/bin/env bash
# P53 fatigue, P54 bolted joint, P55 weld (2026-11-29), check_metal_strength. AC:
# docs/superpowers/specs/2026-11-29-p53-p55-metal-strength-ac.md. Hand-computed references (Shigley 10th ed.):
#  FATIGUE steel, Sut 690, Sy 580, machined, rotating bending, d 32, reliability 50 %, Kt 1.7, q 0.8:
#    ka = 4.51 * 690^-0.265 = 4.51 * exp(-0.265 * 6.536692) = 4.51 * 0.176891 = 0.79778
#    kb = 1.24 * 32^-0.107 = 1.24 * exp(-0.107 * 3.465736) = 1.24 * 0.690158 = 0.85580; kc = kd = ke = 1
#    Se = 0.5 * 690 * 0.79778 * 0.85580 = 345 * 0.682734 = 235.5; Kf = 1 + 0.8 * 0.7 = 1.560
#    shaft_ok sigma 60/40 nominal -> 93.6/62.4: Goodman 1 / (93.6/235.54 + 62.4/690) = 1 / (0.397385 + 0.090435) = 2.0499 -> 2.05
#      Gerber 0.5 (690/62.4)^2 (0.397385) (-1 + sqrt(1 + (2*62.4*235.54 / (690*93.6))^2)) = 24.295 * 0.098709 = 2.40
#      ASME 1 / sqrt(0.397385^2 + (62.4/580)^2) = 1 / 0.411692 = 2.43; yield 580 / (93.6 + 62.4) = 3.72
#    shaft_fail sigma_a 70 -> 109.2: Goodman 1 / (0.463615 + 0.090435) = 1.8049 -> 1.80 < 2 FAIL; Gerber 28.344 * 0.073406 = 2.08
#      (shaft_gerber: same loads, criterion gerber -> OK); ASME 1 / 0.475935 = 2.10; yield 580 / 171.6 = 3.38
#  FATIGUE aluminium (no endurance limit): Sut 310, Sy 276, Sf 96.5 MPa at 5e8 cycles (user datasheet value), machined,
#    axial: ka = 4.51 * 310^-0.265 = 4.51 * 0.21867 = 0.9862, kb 1, kc 0.85 -> Se = 96.5 * 0.9862 * 0.85 = 80.9;
#    sigma 30/20, Kt 1: Goodman 1 / (30/80.892 + 20/310) = 1 / (0.37087 + 0.06452) = 2.30
#  BOLT M12x1.75 class 10.9 (Sp 830, Sut 1040), grip 40 (10 threaded), E 207000 bolt and members, reusable, Se 162 given:
#    At = pi/4 (12 - 0.9382*1.75)^2 = pi/4 * 10.35815^2 = 84.27; Ad = pi/4 144 = 113.10
#    kb = Ad At E / (Ad lt + At ld) = 113.10*84.27*207000 / (1130.97 + 2528.01) = 1.9728e9 / 3658.98 = 539.2 kN/mm
#    km = 0.5774 pi E d / (2 ln(5 (0.5774*40 + 6) / (0.5774*40 + 30))) = 4505855 / (2 ln 2.73994) = 4505855 / 2.01587 = 2235.2 kN/mm
#    C = 539.2 / 2774.3 = 0.194; Fp = 84.27 * 830 = 69942 N; Fi = 0.75 Fp = 52456 N
#    bolt_ok P 15000: n0 = 52456 / (15000 * 0.80566) = 4.34; nL = (69942 - 52456) / (0.19434 * 15000) = 6.00;
#      np = 69942 / (2915.1 + 52456) = 1.26; sigma_a = 2915.1 / (2 * 84.27) = 17.30, sigma_i = 622.5,
#      nf = 162 (1040 - 622.5) / (1040 * 17.30 + 162 * 17.30) = 67635 / 20791 = 3.25
#    bolt_fail P 40000: n0 = 52456 / 32226 = 1.63 FAIL; nL = 17485 / 7773.5 = 2.25; np = 69942 / 60230 = 1.16;
#      sigma_a = 46.12, nf = 67635 / (46.12 * 1202) = 1.22 FAIL
#  WELD two horizontal fillets 50 long at y = +-25 (x 0..50), centroid (25, 0); Ju per line 50^3/12 + 50 * 25^2 = 41666.7
#    weld_ok h 6: t = 0.707 * 6 = 4.242, A = 424.2, J = 4.242 * 83333.3 = 353500; Fy -10000 at x 150 -> T = -1.25e6 Nmm
#      primary 10000 / 424.2 = 23.57; secondary at (50, 25): 1.25e6 * 25 / 353500 = 88.40 per component
#      |tau| = sqrt(88.40^2 + (88.40 + 23.57)^2) = sqrt(7814.9 + 12538.6) = 142.7 <= 0.30 * 70 ksi = 0.30 * 482.6 = 144.8 OK
#    weld_fail h 5: everything x 6/5 -> 171.2 > 144.8 FAIL
#    weld_bend h 6: Fz 5000 at (25, 50): 5000 / 424.2 + 5000 * 50 * 25 / (4.242 * 2 * 50 * 25^2) = 11.79 + 23.57 = 35.4
#  BUTT one 100 mm line, plate 6 (throat = 6, no 0.707), Fx 30000 at its centre: 30000 / 600 = 50.0 <= allow 100
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
C="check-metal-strength"
ST='"material": "steel", "Sut_mpa": 690, "Sy_mpa": 580, "surface": "machined", "loading": "bending", "d_mm": 32, "reliability": 50, "kt": 1.7, "q": 0.8, "safety": 2'
B='"type": "bolted_joint", "d_mm": 12, "pitch_mm": 1.75, "property_class": "10.9", "Se_mpa": 162, "grip_mm": 40, "threaded_in_grip_mm": 10, "bolt_E_mpa": 207000, "member_E_mpa": 207000, "preload": "reusable", "safety": 2'
W='"type": "weld", "lines": [[[0, 25], [50, 25]], [[0, -25], [50, -25]]], "electrode": "E70"'
cat > "$t/metal_loads.json" <<J
{"cases": [
 {"name": "shaft_ok", "type": "fatigue", $ST, "sigma_a_mpa": 60, "sigma_m_mpa": 40, "criterion": "goodman"},
 {"name": "shaft_fail", "type": "fatigue", $ST, "sigma_a_mpa": 70, "sigma_m_mpa": 40, "criterion": "goodman"},
 {"name": "shaft_gerber", "type": "fatigue", $ST, "sigma_a_mpa": 70, "sigma_m_mpa": 40, "criterion": "gerber"},
 {"name": "al_bracket", "type": "fatigue", "material": "aluminium", "Sut_mpa": 310, "Sy_mpa": 276, "Sf_mpa": 96.5, "cycles": 5e8,
  "surface": "machined", "loading": "axial", "reliability": 50, "kt": 1, "sigma_a_mpa": 30, "sigma_m_mpa": 20, "criterion": "goodman", "safety": 2},
 {"name": "bolt_ok", $B, "load_N": 15000},
 {"name": "bolt_fail", $B, "load_N": 40000},
 {"name": "weld_ok", $W, "joint": "fillet", "h_mm": 6, "force_N": [0, -10000, 0], "at": [150, 0]},
 {"name": "weld_fail", $W, "joint": "fillet", "h_mm": 5, "force_N": [0, -10000, 0], "at": [150, 0]},
 {"name": "weld_bend", $W, "joint": "fillet", "h_mm": 6, "force_N": [0, 0, 5000], "at": [25, 50]},
 {"name": "butt", "type": "weld", "joint": "butt", "h_mm": 6, "lines": [[[0, 0], [100, 0]]], "force_N": [30000, 0, 0], "at": [50, 0], "allow_mpa": 100}
]}
J
o=$("$SCAD_CHECK_BIN" "$C" --project-dir "$t" 2>&1); r=$?
[ "$r" -eq 3 ] || { echo "expected exit 3, got $r"; echo "$o"; exit 1; }
want=("OK   fatigue shaft_ok (steel, goodman): Se 235.5 MPa (Se' 345.0, ka 0.798, kb 0.856, kc 1, kd 1, ke 1), Kf 1.560, sigma_a 93.6, sigma_m 62.4 MPa; n goodman 2.05, gerber 2.40, asme 2.43, yield 3.72 (safety 2)"
      "FAIL fatigue shaft_fail (steel, goodman): Se 235.5 MPa" "n goodman 1.80, gerber 2.08, asme 2.10, yield 3.38"
      "n goodman 1.80 < safety 2"
      "OK   fatigue shaft_gerber (steel, gerber)"
      "OK   fatigue al_bracket (aluminium, goodman): Se 80.9 MPa (Sf 96.5 at 5e+08 cycles, ka 0.986, kb 1, kc 0.85, kd 1, ke 1), Kf 1.000, sigma_a 30.0, sigma_m 20.0 MPa; n goodman 2.30"
      "OK   bolted_joint bolt_ok: M12x1.75 10.9, At 84.27 mm2, kb 539.2 kN/mm, km 2235.2 kN/mm, C 0.194, Fi 52456 N (0.75 Fp); n0 4.34, nL 6.00, np 1.26, nf 3.25 (safety 2)"
      "FAIL bolted_joint bolt_fail:" "n0 1.63, nL 2.25, np 1.16, nf 1.22" "separation n0 1.63 < safety 2" "fatigue nf 1.22 < safety 2"
      "OK   weld weld_ok (fillet, throat 4.242 mm): A 424.2 mm2, J 353500 mm4, tau 142.7 MPa (allow 144.8)"
      "FAIL weld weld_fail (fillet, throat 3.535 mm)" "tau 171.2 MPa > allow 144.8"
      "OK   weld weld_bend (fillet, throat 4.242 mm): A 424.2 mm2, J 353500 mm4, tau 35.4 MPa"
      "OK   weld butt (butt, throat 6.000 mm): A 600.0 mm2" "tau 50.0 MPa (allow 100.0)"
      "METAL: 10 case(s), 3 failure(s)")
for w in "${want[@]}"; do grep -qF -- "$w" <<< "$o" || { echo "missing: $w"; echo "$o"; exit 1; }; done
# no metal_loads.json: nothing to check (exit 2, SKIP)
o=$("$SCAD_CHECK_BIN" "$C" --project-dir "$t/none" 2>&1); r=$?
[ "$r" -eq 2 ] && grep -q '^SKIP' <<< "$o" || { echo "no file: expected exit 2 + SKIP, got $r: $o"; exit 1; }
# usage errors (exit 4): missing material value, aluminium without Sf at N cycles, unknown or out-of-range bolt class,
# bolt without Se, weld without allowable, notch without q
extract_case() {
    awk -v needle="\"name\": \"$1\"" 'index($0, needle) { keep=1 } keep { print; if ($0 ~ /}/) exit }' "$t/metal_loads.json"
}
bad() {
    case "$1" in
        nosut) pick=shaft_ok; edit='s/, "Sut_mpa": [^,}]*//' ;;
        alnosf) pick=al_bracket; edit='s/, "Sf_mpa": [^,}]*//' ;;
        alnocycles) pick=al_bracket; edit='s/, "cycles": [^,}]*//' ;;
        class) pick=bolt_ok; edit='s/"property_class": "10.9"/"property_class": "7.7"/' ;;
        range) pick=bolt_ok; edit='s/"d_mm": 12, "pitch_mm": 1.75/"d_mm": 24, "pitch_mm": 3/' ;;
        nose) pick=bolt_ok; edit='s/, "Se_mpa": [^,}]*//' ;;
        noallow) pick=weld_ok; edit='s/, "electrode": "E70"//' ;;
        noq) pick=shaft_ok; edit='s/, "q": [^,}]*//' ;;
    esac
    { printf '{"cases": [\n'; extract_case "$pick" | sed "$edit" | sed 's/},$/}/'; printf '\n]}\n'; } > "$t/metal_loads.json.bad"
    "$SCAD_CHECK_BIN" "$C" --project-dir "$t" --loads metal_loads.json.bad >/dev/null 2>&1; echo $?
}
for k in nosut alnosf alnocycles class range nose noallow noq; do r=$(bad $k); [ "$r" -eq 4 ] || { echo "$k: expected exit 4, got $r"; exit 1; }; done
[ -n "${SCAD_MUTANT_INNER:-}" ] && exit 0
# wired: validate_scad.sh --all runs it and says FAIL for an overloaded weld
mkdir -p "$t/v/parts"; printf '%s\n' '$fa = 2; $fs = 0.3;' > "$t/v/params.scad"; printf 'cube([10, 10, 10]);\n' > "$t/v/parts/box.scad"
{ printf '{"cases": [\n'; extract_case weld_fail | sed 's/},$/}/'; printf '\n]}\n'; } > "$t/v/metal_loads.json"
o=$(cd "$t/v" && bash "$SCAD_MODELER_SCRIPTS/validate_scad.sh" --all 2>&1)
grep -q 'CHECK_RESULT metal=FAIL' <<< "$o" || { echo "validate: metal_loads.json not checked:"; grep -E 'CHECK_RESULT|METAL' <<< "$o"; exit 1; }
exit 0
