#!/usr/bin/env bash
# P46 (2026-11-29): operating temperature vs heat deflection temperature (ISO 75, 0.45 MPa), from the Bambu TDS
# V2.0 tables read 2026-11-29: PLA Basic 57 C, PETG Basic 69 C. Hand checks: PLA at 50 C, margin 0 -> 50 <= 57 OK;
# margin 10 -> 50 > 47 FAIL (a motor mount); PLA at 60 C -> FAIL; PETG at 50 C, margin 10 -> 50 <= 59 OK.
# A material without hdt_c is NOT CHECKED (WARN), never a silent pass and never a guessed number.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
C="check-strength"
th() { printf '{"name": "%s", "type": "thermal", "material": "%s", "env_temp_c": %s%s}' "$1" "$2" "$3" "$4"; }
cat > "$t/loads.json" <<J
{"cases": [$(th pla_room "PLA Basic" 50 ''), $(th pla_motor "PLA Basic" 50 ', "margin_c": 10'), $(th pla_hot "PLA Basic" 60 ''),
 $(th petg_motor "PETG Basic" 50 ', "margin_c": 10')]}
J
o=$("$SCAD_CHECK_BIN" "$C" --project-dir "$t" 2>&1); r=$?
[ "$r" -eq 3 ] || { echo "expected exit 3, got $r"; echo "$o"; exit 1; }
want=("OK   thermal pla_room: PLA Basic at 50 C (HDT 57 C at 0.45 MPa, margin 0 C)"
      "FAIL thermal pla_motor: PLA Basic at 50 C (HDT 57 C at 0.45 MPa, margin 10 C)" "env 50 C > HDT 57 C - margin 10 C"
      "FAIL thermal pla_hot:"
      "OK   thermal petg_motor: PETG Basic at 50 C (HDT 69 C at 0.45 MPa, margin 10 C)"
      "STRENGTH: 0 insert(s), 4 load case(s), 2 failure(s)")
for w in "${want[@]}"; do grep -qF <<< "$o" "$w" || { echo "missing: $w"; echo "$o"; exit 1; }; done
# a material without hdt_c: WARN, not judged (copy of the scripts with the value removed)
mkdir -p "$t/s"; cp -RL "$SCAD_MODELER_SCRIPTS/../references" "$t/s/references"
sed '/"PLA Basic"/s/, "hdt_c": 57//' "$t/s/references/materials.json" > "$t/s/references/materials.tmp"
mv "$t/s/references/materials.tmp" "$t/s/references/materials.json"
echo "{\"cases\": [$(th pla_room "PLA Basic" 50 '')]}" > "$t/l2.json"
o=$(SCAD_MODELER_SKILL_ROOT="$t/s" "$SCAD_CHECK_BIN" check-strength --project-dir "$t" --loads l2.json 2>&1); r=$?
[ "$r" -eq 0 ] && grep -q "^WARN thermal pla_room" <<< "$o" && grep -q "NOT CHECKED" <<< "$o" || { echo "no hdt_c: expected WARN NOT CHECKED, rc 0: $o"; exit 1; }
# negative margin is a usage error
echo "{\"cases\": [$(th bad "PLA Basic" 50 ', "margin_c": -5')]}" > "$t/l3.json"
"$SCAD_CHECK_BIN" "$C" --project-dir "$t" --loads l3.json >/dev/null 2>&1; r=$?
[ "$r" -eq 4 ] || { echo "negative margin: expected exit 4, got $r"; exit 1; }
exit 0
