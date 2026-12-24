#!/usr/bin/env bash
# P31 rest / P32 (2026-11-29): hollow shaft (torsion + bending) and compression spring, analytic cases.
# Hand-computed references (Shigley; Wikipedia "Torsion (mechanics)", "Section modulus", "Coil spring"):
#  shaft D 10, d 6: D^4 - d^4 = 10000 - 1296 = 8704.
#    T 2000 N mm: tau = 16 T D / (pi (D^4 - d^4)) = 320000 / 27344.4 = 11.70 MPa (solid d 0: 320000 / 31415.9 = 10.19)
#    M 1000 N mm: sigma = 32 M D / (pi (D^4 - d^4)) = 320000 / 27344.4 = 11.70; von Mises sqrt(11.70^2 + 3 * 11.70^2) = 23.41
#    PETG Basic X-Y 43, Z 36, safety 2: axis horizontal -> X-Y 21.5 -> 23.41 FAIL; d 4 (D^4 - d^4 = 9744): tau 10.45,
#    sigma 10.45, vm 20.91 <= 21.5 OK; shear allowance from shear_mpa 30 / 2 = 15 (datasheet -> FAIL possible).
#    axis vertical (along print_up): sigma crosses the layers -> Z 36 / 2 = 18.0.
#  spring d 1, D 8, na 8, nt 10, G 79300: k = G d^4 / (8 D^3 na) = 79300 / 32768 = 2.420 N/mm; Ls = nt d = 10.
#    L0 30, L1 25, L2 15: F1 = 12.10 N, F2 = 36.30 N; C = 8, Wahl K = 31/28 + 0.615/8 = 1.1840;
#    tau = K 8 F2 D / (pi d^3) = 1.1840 * 2323.2 / pi = 875.6 MPa (max_shear_mpa 900 OK, 800 FAIL); L2 9 < Ls 10 = coil bind FAIL.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
C="check-strength"
cat > "$t/loads.json" <<'J'
{"cases": [
 {"name": "hollow_fail", "type": "shaft", "od_mm": 10, "id_mm": 6, "torque_Nmm": 2000, "moment_Nmm": 1000, "axis": [1,0,0], "material": "PETG Basic", "safety": 2.0, "shear_mpa": 30},
 {"name": "hollow_ok", "type": "shaft", "od_mm": 10, "id_mm": 4, "torque_Nmm": 2000, "moment_Nmm": 1000, "axis": [1,0,0], "material": "PETG Basic", "safety": 2.0, "shear_mpa": 30},
 {"name": "solid_torsion", "type": "shaft", "od_mm": 10, "torque_Nmm": 2000, "axis": [1,0,0], "material": "PETG Basic", "safety": 2.0, "shear_mpa": 30},
 {"name": "upright", "type": "shaft", "od_mm": 10, "id_mm": 4, "torque_Nmm": 2000, "moment_Nmm": 1000, "axis": [0,0,1], "material": "PETG Basic", "safety": 2.0, "shear_mpa": 30},
 {"name": "spring_ok", "type": "spring", "ends": "ground", "wire_d_mm": 1, "mean_d_mm": 8, "active_coils": 8, "total_coils": 10, "free_length_mm": 30, "installed_length_mm": 25, "working_length_mm": 15, "G_mpa": 79300, "max_shear_mpa": 900},
 {"name": "spring_overstress", "type": "spring", "ends": "ground", "wire_d_mm": 1, "mean_d_mm": 8, "active_coils": 8, "total_coils": 10, "free_length_mm": 30, "installed_length_mm": 25, "working_length_mm": 15, "G_mpa": 79300, "max_shear_mpa": 800},
 {"name": "spring_bind", "type": "spring", "ends": "ground", "wire_d_mm": 1, "mean_d_mm": 8, "active_coils": 8, "total_coils": 10, "free_length_mm": 30, "installed_length_mm": 25, "working_length_mm": 9, "G_mpa": 79300, "max_shear_mpa": 900}
]}
J
o=$("$SCAD_CHECK_BIN" "$C" --project-dir "$t" 2>&1); r=$?
[ "$r" -eq 3 ] || { echo "expected exit 3, got $r"; echo "$o"; exit 1; }
want=("FAIL shaft hollow_fail: D 10 d 6, tau 11.70 MPa, sigma 11.70 MPa, von Mises 23.41 MPa (allow 21.5, X-Y; shear allow 15.0)"
      "OK   shaft hollow_ok: D 10 d 4, tau 10.45 MPa, sigma 10.45 MPa, von Mises 20.91 MPa (allow 21.5, X-Y"
      "OK   shaft solid_torsion: D 10 d 0, tau 10.19 MPa, sigma 0.00 MPa"
      "FAIL shaft upright: D 10 d 4, tau 10.45 MPa, sigma 10.45 MPa, von Mises 20.91 MPa (allow 18.0, Z"
      "OK   spring spring_ok: k 2.420 N/mm, F 12.10 N at 25, 36.30 N at 15, solid 10.00 mm, ground ends, tau 875.6 MPa (Wahl 1.184, allow 900)"
      "FAIL spring spring_overstress:" "tau 875.6 MPa > 800"
      "FAIL spring spring_bind:" "coil bind: working length 9.00 < solid length 10.00"
      "STRENGTH: 0 insert(s), 7 load case(s), 5 failure(s)")   # spring_bind: coil bind + overstress
for w in "${want[@]}"; do grep -qF <<< "$o" "$w" || { echo "missing: $w"; echo "$o"; exit 1; }; done
# a bore at least the outside diameter is a usage error, never a pass
sed 's/"id_mm": 6/"id_mm": 10/' "$t/loads.json" > "$t/loads.tmp"; mv "$t/loads.tmp" "$t/loads.json"
"$SCAD_CHECK_BIN" "$C" --project-dir "$t" >/dev/null 2>&1; r=$?
[ "$r" -eq 4 ] || { echo "id >= od: expected exit 4, got $r"; exit 1; }
exit 0
