#!/usr/bin/env bash
# P49b (2026-11-29): check_relations -- declared relations between positioned parts (relations.json).
# Hand references (make_meshes): lid top z 20 vs base rim z 20 -> offset 0.000; proud lid 20.3 -> 0.300 FAIL.
#  peg on the d10 bore axis -> 0; peg 0.3 mm off in x -> offset 0.300 FAIL; peg tilted 2 deg -> angle 2.00 FAIL.
#  wall normal x vs bracket normal z -> 90 deg; bracket tilted 3 deg about y -> 87.00 (perpendicular FAIL) and
#  3.00 against the base bottom (parallel FAIL). arm_l = arm_r mirrored about x = 0 -> PASS; arm_bad = arm_r moved
#  -40 in x (same bbox and volume as the mirror, not mirrored) -> FAIL.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
C="check-relations"
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
mkdir -p "$t/build/positioned"; sh "$here/make_meshes.sh" "$t/build/positioned" || exit 1
Z='"normals": [[0, 0, 1], [0, 0, 1]]'; P='"plane": {"point": [0, 0, 0], "normal": [1, 0, 0]}'
cat > "$t/relations.json" <<J
{"relations": [
 {"type": "coplanar", "parts": ["base", "lid_ok"], $Z},
 {"type": "coplanar", "parts": ["base", "lid_proud"], $Z},
 {"type": "coaxial", "parts": ["plate", "peg_ok"], "axis": [0, 0, 1]},
 {"type": "coaxial", "parts": ["plate", "peg_off"], "axis": [0, 0, 1]},
 {"type": "coaxial", "parts": ["plate", "peg_tilt"], "axis": [0, 0, 1]},
 {"type": "coaxial", "parts": ["plate2", "peg2"], "axis": [0, 0, 1], "near": [185, 0, 5]},
 {"type": "perpendicular", "parts": ["wall", "bracket_ok"]},
 {"type": "perpendicular", "parts": ["wall", "bracket_tilt"]},
 {"type": "parallel", "parts": ["base", "bracket_ok"]},
 {"type": "parallel", "parts": ["base", "bracket_tilt"], "angle_deg": 1},
 {"type": "symmetric", "parts": ["arm_r", "arm_l"], $P},
 {"type": "symmetric", "parts": ["arm_r", "arm_bad"], $P}
]}
J
o=$("$SCAD_CHECK_BIN" "$C" --project-dir "$t" 2>&1); r=$?
[ "$r" -eq 3 ] || { echo "expected exit 3, got $r"; echo "$o"; exit 1; }
want=("OK   coplanar base ~ lid_ok: angle 0.00 deg, offset 0.000 mm"
      "FAIL coplanar base ~ lid_proud: angle 0.00 deg, offset 0.300 mm"
      "OK   coaxial plate ~ peg_ok: angle 0.00 deg, offset 0.000 mm"
      "FAIL coaxial plate ~ peg_off: angle 0.00 deg, offset 0.300 mm"
      "FAIL coaxial plate ~ peg_tilt: angle 2.00 deg"
      "OK   coaxial plate2 ~ peg2: angle 0.00 deg, offset 0.000 mm"
      "OK   perpendicular wall ~ bracket_ok: angle 90.00 deg"
      "FAIL perpendicular wall ~ bracket_tilt: angle 87.00 deg"
      "OK   parallel base ~ bracket_ok: angle 0.00 deg"
      "FAIL parallel base ~ bracket_tilt: angle 3.00 deg (tol 1 deg)"
      "OK   symmetric arm_r ~ arm_l: deviation 0.000 mm"
      "FAIL symmetric arm_r ~ arm_bad: deviation"
      "RELATIONS: 12 relation(s), 6 failure(s)")
for w in "${want[@]}"; do grep -qF <<< "$o" "$w" || { echo "missing: $w"; echo "$o"; exit 1; }; done
[ "$(grep -c 'Hint:' <<< "$o")" -ge 6 ] || { echo "expected a Hint: for every FAIL"; echo "$o"; exit 1; }
# no relations.json: nothing to check (exit 2, SKIP)
mkdir "$t/none"; o=$("$SCAD_CHECK_BIN" "$C" --project-dir "$t/none" 2>&1); r=$?
[ "$r" -eq 2 ] && grep -q '^SKIP' <<< "$o" || { echo "no file: expected exit 2 + SKIP, got $r: $o"; exit 1; }
# usage errors and ambiguous selections: exit 4, never a guess
bad() { echo "{\"relations\": [$2]}" > "$t/bad.json"; o=$("$SCAD_CHECK_BIN" "$C" --project-dir "$t" --relations bad.json 2>&1); r=$?
    [ "$r" -eq 4 ] || { echo "$1: expected exit 4, got $r: $o"; exit 1; }; }
bad unknown_part '{"type": "parallel", "parts": ["base", "nosuch"]}'
bad unknown_type '{"type": "tangent", "parts": ["base", "cube"]}'
bad one_part '{"type": "parallel", "parts": ["base"]}'
bad cube_largest_ambiguous '{"type": "parallel", "parts": ["base", "cube"]}'
bad two_bores_no_near '{"type": "coaxial", "parts": ["plate2", "peg2"], "axis": [0, 0, 1]}'
bad no_cylinder '{"type": "coaxial", "parts": ["cube", "peg_ok"], "axis": [0, 0, 1]}'
bad coaxial_no_axis '{"type": "coaxial", "parts": ["plate", "peg_ok"]}'
bad coplanar_no_normals '{"type": "coplanar", "parts": ["base", "lid_ok"]}'
bad no_face_on_normal '{"type": "coplanar", "parts": ["base", "lid_ok"], "normals": [[1, 1, 0], [0, 0, 1]]}'
bad symmetric_no_plane '{"type": "symmetric", "parts": ["arm_r", "arm_l"]}'
[ -n "${SCAD_MUTANT_INNER:-}" ] && exit 0
# wired: validate_scad.sh --all renders the positioned parts and says FAIL for a lid 0.3 mm proud
mkdir -p "$t/v/parts"; printf '%s\n' '$fa = 2; $fs = 0.3;' > "$t/v/params.scad"
printf 'module base(){difference(){cube([40,40,20]); translate([5,5,17]) cube([30,30,4]);}}\nbase();\n' > "$t/v/parts/base.scad"
printf 'module lid(){cube([29.6,29.6,3]);}\nlid();\n' > "$t/v/parts/lid.scad"
cat > "$t/v/assembly.scad" <<'S'
use <parts/base.scad>
use <parts/lid.scad>
MODE = is_undef(MODE) ? "assembly" : MODE;
PART = is_undef(PART) ? "" : PART;
if (MODE=="assembly" || PART=="base") base();
if (MODE=="assembly" || PART=="lid") translate([5.2,5.2,17.3]) lid();
S
echo '{"relations": [{"type": "coplanar", "parts": ["base", "lid"], "normals": [[0, 0, 1], [0, 0, 1]]}]}' > "$t/v/relations.json"
o=$(cd "$t/v" && bash "$SCAD_MODELER_SCRIPTS/validate_scad.sh" --all 2>&1)
grep -q 'CHECK_RESULT relations=FAIL' <<< "$o" && grep -q 'offset 0.300' <<< "$o" \
    || { echo "validate: relations.json not checked:"; grep -E 'CHECK_RESULT|relation|coplanar' <<< "$o"; exit 1; }
exit 0
