#!/usr/bin/env bash
# Out-of-range or non-finite inputs must never PASS, and huge spans must not hang.
# check-strength: usage 4, fail 3; check-metal-strength: usage 4 (scad-check list --exit-map).
# Positive controls keep the hand-checked numbers of strength_formulas / metal_fatigue_bolt_weld.
set -uo pipefail

SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-$HOME/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
fails=0
# run <cmd> <want-rc> <grep-text|-> <case-json>; perl alarm kills a hang after 20 s (rc 142)
run() {
    local cmd=$1 want=$2 text=$3 file=loads.json o r
    [ "$cmd" = check-metal-strength ] && file=metal_loads.json
    rm -f "$t/loads.json" "$t/metal_loads.json"
    printf '{"cases":[%s]}' "$4" > "$t/$file"
    o=$(perl -e 'alarm 20; exec @ARGV' "$SCAD_CHECK_BIN" "$cmd" --project-dir "$t" 2>&1); r=$?
    if [ "$r" -ne "$want" ] || { [ "$text" != - ] && ! grep -qF -- "$text" <<< "$o"; }; then
        echo "FAIL [$cmd] want rc $want '$text', got rc $r: $4"; echo "$o" | head -5; fails=$((fails + 1))
    fi
}
S='check-strength'
PULL='"name":"p","type":"screw_pullout","thread_d_mm":3,"engagement_mm":6,"shear_mpa":10'
PF='"name":"f","type":"press_fit","shaft_d_mm":10,"hub_nu":0.35,"shaft_E_mpa":200000,"shaft_nu":0.3,"axis":[0,0,1]'
SP='"name":"s","type":"spring","wire_d_mm":1,"mean_d_mm":8,"active_coils":8,"total_coils":10,"free_length_mm":30,"installed_length_mm":25,"working_length_mm":15,"max_shear_mpa":1000'
SNAP='"name":"a","type":"snap","length_mm":10,"thickness_mm":1,"width_mm":5,"deflection_mm":1,"E_mpa":2000,"max_strain":0.05'

# positive controls: unchanged numbers
run $S 0 "OK   screw_pullout p: tau 2.97 MPa (allow 5.0" "{$PULL,\"pitch_mm\":0.5,\"force_N\":50}"
# H28 alone passes 100 N (2.02 MPa); the RP-1228 area (16.81 mm2) gives 5.95 MPa > 5.0
run $S 3 "FAIL screw_pullout p: tau 5.95 MPa (allow 5.0" "{$PULL,\"pitch_mm\":0.5,\"force_N\":100}"
run $S 0 "OK   press_fit f: contact 9.88 MPa, hoop 16.5 MPa (allow 21.5, X-Y)" "{$PF,\"hub_od_mm\":20,\"interference_mm\":0.1,\"hub_E_mpa\":2000}"
run $S 0 "OK   spring s:" "{$SP,\"G_mpa\":79000}"
run $S 0 "mate 2.65 N" "{$SNAP,\"lead_angle_deg\":30,\"friction\":0.3,\"max_mate_force_N\":100}"
# negative torque is a direction: same stress as the positive one
run $S 0 "tau 1.27 MPa" '{"name":"h","type":"shaft","od_mm":20,"torque_Nmm":-2000,"material":"PETG Basic"}'
run $S 0 "tau 1.27 MPa" '{"name":"h","type":"shaft","od_mm":20,"torque_Nmm":2000,"material":"PETG Basic"}'

# 1. analytic inputs out of range -> usage 4
run $S 4 "pitch_mm must be > 0" "{$PULL,\"pitch_mm\":0,\"force_N\":100}"
run $S 4 "pitch_mm must be > 0" "{$PULL,\"pitch_mm\":-0.5,\"force_N\":100}"
run $S 4 "pitch_mm too coarse for thread_d_mm" "{$PULL,\"pitch_mm\":5,\"force_N\":100}"
run $S 4 "engagement_mm must be > 0" "{\"name\":\"p\",\"type\":\"screw_pullout\",\"thread_d_mm\":3,\"engagement_mm\":-6,\"pitch_mm\":0.5,\"force_N\":100}"
run $S 4 "force_N must be > 0" "{$PULL,\"pitch_mm\":0.5,\"force_N\":-100}"
run $S 4 "hub_od_mm > shaft_d_mm" "{$PF,\"hub_od_mm\":10,\"interference_mm\":0.1,\"hub_E_mpa\":2000}"
run $S 4 "hub_od_mm > shaft_d_mm" "{$PF,\"hub_od_mm\":8,\"interference_mm\":0.1,\"hub_E_mpa\":2000}"
run $S 4 "hub_E_mpa must be > 0" "{$PF,\"hub_od_mm\":20,\"interference_mm\":0.1,\"hub_E_mpa\":0}"
run $S 4 "hub_E_mpa must be > 0" "{$PF,\"hub_od_mm\":20,\"interference_mm\":0.1,\"hub_E_mpa\":-2000}"
run $S 4 "interference_mm >= 0" "{$PF,\"hub_od_mm\":20,\"interference_mm\":-0.1,\"hub_E_mpa\":2000}"
run $S 4 "computed" '{"name":"h","type":"shaft","od_mm":1e-200,"torque_Nmm":1,"material":"PETG Basic"}'
run $S 4 "need G_mpa > 0" "{$SP,\"G_mpa\":-79000}"
run $S 4 "missing numeric moment_Nmm" '{"name":"h","type":"shaft","od_mm":20,"torque_Nmm":1,"moment_Nmm":"nan","material":"PETG Basic"}'
run $S 4 "missing numeric max_strain" "{\"name\":\"a\",\"type\":\"snap\",\"length_mm\":10,\"thickness_mm\":1,\"width_mm\":5,\"deflection_mm\":1,\"E_mpa\":2000,\"max_strain\":\"nan\"}"
# self-locking snap with a mate-force limit -> FAIL 3
run $S 3 "self-locking" "{$SNAP,\"lead_angle_deg\":80,\"friction\":0.5,\"max_mate_force_N\":10}"

# 3. huge beam/column spans finish (no hang) and do not pass
printf 'solid c\n' > "$t/cube.stl"
for f in "0 0 0 1 0 0 1 1 0" "0 0 0 1 1 0 0 1 0" "0 0 1 1 1 1 1 0 1" "0 0 1 0 1 1 1 1 1" \
         "0 0 0 1 0 1 1 0 0" "0 0 0 0 0 1 1 0 1" "0 1 0 1 1 0 1 1 1" "0 1 0 1 1 1 0 1 1" \
         "0 0 0 0 1 0 0 1 1" "0 0 0 0 1 1 0 0 1" "1 0 0 1 1 1 1 1 0" "1 0 0 1 0 1 1 1 1"; do
    set -- $f
    printf 'facet normal 0 0 0\nouter loop\nvertex %s %s %s\nvertex %s %s %s\nvertex %s %s %s\nendloop\nendfacet\n' "$@" >> "$t/cube.stl"
done
printf 'endsolid c\n' >> "$t/cube.stl"
mkdir -p "$t/build/positioned"; sed 's/ 1/ 10/g' "$t/cube.stl" > "$t/build/positioned/blk.stl"
run $S 3 "no material" '{"name":"b","part":"blk","support":[0,5,5],"at":[1e12,5,5],"force_N":[0,0,-1],"material":"PETG Basic"}'
run $S 3 "no material" '{"name":"c","type":"column","part":"blk","from":[5,5,0],"to":[5,5,1e12],"K":1,"E_mpa":2000,"force_N":1,"material":"PETG Basic"}'
run $S 0 "OK   load b on blk" '{"name":"b","part":"blk","support":[0,5,5],"at":[10,5,5],"force_N":[0,0,-1],"material":"PETG Basic"}'
rm -r "$t/build"

# 2. metal: non-finite strings and out-of-range values -> usage 4
M='check-metal-strength'
FAT='"name":"s","type":"fatigue","material":"steel","Sy_mpa":580,"surface":"machined","loading":"bending","d_mm":32,"reliability":50,"criterion":"goodman"'
fat() { # field=value overrides on the base fatigue case
    local sut=690 kt=1.7 q=0.8 safety=2 sa=60 sm=40
    for kv in "$@"; do eval "$kv"; done
    printf '{%s,"Sut_mpa":%s,"kt":%s,"q":%s,"safety":%s,"sigma_a_mpa":%s,"sigma_m_mpa":%s}' "$FAT" "$sut" "$kt" "$q" "$safety" "$sa" "$sm"
}
run $M 0 "n goodman 2.05" "$(fat)"
for kv in 'safety="\"nan\""' 'sut="\"nan\""' 'kt="\"nan\""' 'q="\"nan\""' 'sa="\"nan\""' 'sm="\"inf\""'; do
    run $M 4 "must be a finite number" "$(fat "$kv")"
done
run $M 4 "Sf_mpa must be a finite number" "{$FAT,\"Sut_mpa\":690,\"kt\":1,\"safety\":2,\"sigma_a_mpa\":60,\"sigma_m_mpa\":0,\"Sf_mpa\":\"nan\",\"cycles\":1e6}"
run $M 4 "cycles must be a finite number" "{$FAT,\"Sut_mpa\":690,\"kt\":1,\"safety\":2,\"sigma_a_mpa\":60,\"sigma_m_mpa\":0,\"Sf_mpa\":200,\"cycles\":\"nan\"}"
BOLT='"name":"b","type":"bolted_joint","d_mm":12,"property_class":"10.9","safety":2,"preload":"reusable"'
bolt() {
    local pitch=1.75 grip=40 lt=10 eb=207000 em=207000 se=162 load=12000
    for kv in "$@"; do eval "$kv"; done
    printf '{%s,"pitch_mm":%s,"grip_mm":%s,"threaded_in_grip_mm":%s,"bolt_E_mpa":%s,"member_E_mpa":%s,"Se_mpa":%s,"load_N":%s}' "$BOLT" "$pitch" "$grip" "$lt" "$eb" "$em" "$se" "$load"
}
run $M 0 "OK   bolted_joint b: M12x1.75 10.9, At 84.27 mm2, kb 539.2 kN/mm, km 2235.2 kN/mm, C 0.194" "$(bolt)"
for kv in 'pitch="\"nan\""' 'grip="\"nan\""' 'eb="\"nan\""' 'em="\"nan\""' 'se="\"nan\""' 'load="\"nan\""'; do
    run $M 4 "must be a finite number" "$(bolt "$kv")"
done
run $M 4 "threaded_in_grip_mm must be >= 0" "$(bolt 'lt=-5')"
WELD='"name":"w","type":"weld","joint":"fillet","lines":[[[0,25],[50,25]],[[0,-25],[50,-25]]],"force_N":[0,-1000,0],"at":[150,0]'
run $M 0 "OK   weld w" "{$WELD,\"h_mm\":5,\"electrode\":\"E70\"}"
run $M 4 "h_mm must be a finite number" "{$WELD,\"h_mm\":\"nan\",\"electrode\":\"E70\"}"
run $M 4 "allow_mpa must be a finite number" "{$WELD,\"h_mm\":5,\"allow_mpa\":\"nan\"}"

[ "$fails" -eq 0 ] || { echo "$fails check(s) failed"; exit 1; }
exit 0
