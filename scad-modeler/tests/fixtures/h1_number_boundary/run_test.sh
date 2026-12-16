#!/usr/bin/env bash
# H1 (2026-12-05): one validation layer for user-supplied numbers (scad_core::num). Every reader below
# gets NaN, inf, a wrong JSON type and an out-of-range value and must stop with usage exit 4 (all these
# commands map usage to 4, scad-check list --exit-map); a valid negative signed value (offset, position,
# direction, mean stress) must still be accepted. JSON has no NaN/inf literal: the "nan"/"inf" strings
# and 1e999 (a JSON number with no f64) stand for them. Old code defaulted most of these silently.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-$HOME/Github/Claude_Code_SCAD_Skill/target-h1}/release/scad-check}
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
fails=0
# run <want-rc|ok> <label> <args...>: "ok" = accepted (exit 0 or 3, never usage 4 or crash 1).
# perl alarm turns a hang into rc 142.
run() {
    local want=$1 label=$2 o r; shift 2
    o=$(cd "$t" && perl -e 'alarm 60; exec @ARGV' "$SCAD_CHECK_BIN" "$@" 2>&1); r=$?
    if { [ "$want" = ok ] && [ "$r" -ne 0 ] && [ "$r" -ne 3 ]; } || { [ "$want" != ok ] && [ "$r" -ne "$want" ]; }; then
        echo "FAIL [$label] want rc $want, got $r: $*"; echo "$o" | head -4; fails=$((fails + 1))
    fi
}
# cube <path> <x0> <y0> <z0> <size>: a rendered box (closed, consistently wound)
cube() {
    mkdir -p "$(dirname "$1")"
    printf 'translate([%s, %s, %s]) cube(%s);\n' "$2" "$3" "$4" "$5" > "$t/cube.scad"
    openscad -q --backend=Manifold -o "$1" "$t/cube.scad" >/dev/null 2>&1 || { echo "render $1 failed"; exit 1; }
}
# bad values for one field; $1 builds the JSON for a value; out-of-range value(s) after the label
four() {  # four <label> <writer-fn> <args-to-run...> -- <out-of-range values...>
    local label=$1 writer=$2; shift 2
    local args=() v
    while [ "$1" != -- ]; do args+=("$1"); shift; done; shift
    for v in '"nan"' '"inf"' 1e999 true '"3"' "$@"; do
        "$writer" "$v"; run 4 "$label=$v" "${args[@]}"
    done
}
cube "$t/a.stl" 0 0 0 10
cube "$t/b.stl" 5 5 5 10   # overlaps a by 5 mm on every axis
cube "$t/c.stl" 30 0 0 10  # 20 mm from a

# --- check-metal-strength: kd, tau_*, load_min_N, reliability used to default silently
FAT='"name":"s","type":"fatigue","material":"steel","Sut_mpa":690,"Sy_mpa":580,"surface":"machined","loading":"bending","d_mm":32,"kt":1.7,"q":0.8,"safety":2,"sigma_a_mpa":60,"sigma_m_mpa":40,"criterion":"goodman","kts":1'
fat() { printf '{"cases":[{%s,"reliability":50,%s}]}' "$FAT" "$1" > "$t/metal_loads.json"; }
fat '"kd":1'; run 0 "metal baseline" check-metal-strength --project-dir .
w() { fat "\"kd\":$1"; }; four "metal kd" w check-metal-strength --project-dir . -- 0 -1 null
w() { fat "\"tau_a_mpa\":$1"; }; four "metal tau_a_mpa" w check-metal-strength --project-dir . -- -5
w() { fat "\"tau_m_mpa\":$1"; }; four "metal tau_m_mpa" w check-metal-strength --project-dir . --
w() { printf '{"cases":[{%s,"reliability":%s}]}' "$FAT" "$1" > "$t/metal_loads.json"; }
four "metal reliability" w check-metal-strength --project-dir . -- 42
fat '"tau_a_mpa":5,"tau_m_mpa":-10'; run 0 "metal negative tau_m_mpa" check-metal-strength --project-dir .
BOLT='"name":"b","type":"bolted_joint","d_mm":12,"property_class":"10.9","safety":2,"preload":"reusable","pitch_mm":1.75,"grip_mm":40,"threaded_in_grip_mm":10,"bolt_E_mpa":207000,"member_E_mpa":207000,"Se_mpa":162,"load_N":12000'
w() { printf '{"cases":[{%s,"load_min_N":%s}]}' "$BOLT" "$1" > "$t/metal_loads.json"; }
four "metal load_min_N" w check-metal-strength --project-dir . --
w -2000; run ok "metal negative load_min_N" check-metal-strength --project-dir .
rm -f "$t/metal_loads.json"

# --- check-strength: a numeric string used to parse, a defaulted field used to fall back
PULL='"name":"p","type":"screw_pullout","thread_d_mm":3,"engagement_mm":6,"shear_mpa":10,"pitch_mm":0.5,"force_N":100'
w() { printf '{"cases":[{%s,"safety":%s}]}' "$PULL" "$1" > "$t/loads.json"; }
four "strength safety" w check-strength --project-dir . -- 0 -2
w() { printf '{"cases":[{%s,"engagement_mm":%s}]}' "$PULL" "$1" > "$t/loads.json"; }
four "strength engagement_mm" w check-strength --project-dir . -- -6 null
printf '{"cases":[{"name":"h","type":"shaft","od_mm":20,"torque_Nmm":-2000,"moment_Nmm":-100,"material":"PETG Basic"}]}' > "$t/loads.json"
run 0 "strength negative torque/moment" check-strength --project-dir .
rm -f "$t/loads.json"

# --- check-stackup: tol_mm/nominal_mm as strings used to parse
w() { printf '{"chains":[{"name":"c","links":[{"name":"a","nominal_mm":10,"sign":1,"tol_mm":%s},{"name":"b","nominal_mm":9,"sign":-1,"tol_mm":0.1}]}]}' "$1" > "$t/stackup.json"; }
four "stackup tol_mm" w check-stackup --project-dir . --
printf '{"chains":[{"name":"c","links":[{"name":"a","nominal_mm":10,"sign":1,"dev_mm":[-0.2,-0.1]},{"name":"b","nominal_mm":9,"sign":-1,"tol_mm":0.1}]}]}' > "$t/stackup.json"
run 0 "stackup negative dev_mm" check-stackup --project-dir .
rm -f "$t/stackup.json"

# --- acceptance: through_holes "3" / 2.5 used to become 0 or 2, a bbox string never compared
mkdir -p "$t/acc/parts"; printf '// EXPECTED_BBOX: [10, 10, 10]\n// EXPECTED_THROUGH_HOLES: 0\ncube(10);\n' > "$t/acc/parts/p.scad"
w() { printf '{"parts":{"p":{"bbox":[10,10,10],"through_holes":%s}}}' "$1" > "$t/acc/acceptance.json"; }
four "acceptance through_holes" w acceptance check --project-dir acc -- 2.5 -1
w() { printf '{"parts":{"p":{"bbox":[10,%s,10]}}}' "$1" > "$t/acc/acceptance.json"; }
four "acceptance bbox" w acceptance check --project-dir acc -- 0 -10

# --- check-dynamics: body/axis numbers
mkdir -p "$t/dyn/build/positioned"; cp "$t/a.stl" "$t/dyn/build/positioned/blk.stl"
AX='"name":"l","type":"linear","parts":["blk"],"accel_m_s2":2,"friction_N":1,"motor_force_N":100,"safety":2'
w() { printf '{"bodies":[{"part":"blk","density_kg_m3":1240}],"axes":[{%s,"load_N":%s}]}' "$AX" "$1" > "$t/dyn/dynamics.json"; }
four "dynamics load_N" w check-dynamics --project-dir dyn -- -5
w 5; run 0 "dynamics baseline" check-dynamics --project-dir dyn

# --- check-collisions: expected_interference_mm / bounds / forbidden regions used to default or be skipped
w() { printf '{"contacts":[{"pair":["a","b"],"joint_type":"press_fit","derivation":"fixture","expected_interference_mm":[0,%s]}]}' "$1" > "$t/contacts.json"; }
four "collisions expected_interference_mm" w check-collisions --expected-contacts contacts.json a.stl b.stl -- -1
w() { printf '{"contacts":[{"pair":["a","c"],"joint_type":"touch","forbidden_regions":[[[0,0,0],[1,1,%s]]]}]}' "$1" > "$t/contacts.json"; }
four "collisions forbidden_regions" w check-collisions --expected-contacts contacts.json a.stl c.stl --
printf '{"contacts":[{"pair":["a","c"],"joint_type":"touch","forbidden_regions":[[[-50,-50,-50],[-40,-40,-40]]]}]}' > "$t/contacts.json"
run 0 "collisions negative region coordinates" check-collisions --expected-contacts contacts.json a.stl c.stl
for v in nan inf -1; do run 4 "collisions --min-clearance $v" check-collisions --min-clearance="$v" a.stl c.stl; done

# --- motion-sweep: 1e999 is a JSON number (it passed the old type check) with no f64 -> default 0
w() { printf '{"static":["c"],"motion":[{"id":"m","range_deg":[0,10],"step_deg":5,"min_clearance_mm":%s,"drivers":[{"part":"a","type":"revolute","axis":[0,0,1],"origin":[0,0,0],"ratio":1}]}]}' "$1" > "$t/joints.json"; }
four "motion min_clearance_mm" w motion-sweep --joints joints.json a.stl c.stl -- -0.5
printf '{"static":["c"],"motion":[{"id":"m","range_deg":[-10,0],"step_deg":5,"drivers":[{"part":"a","type":"revolute","axis":[0,0,-1],"origin":[-1,-1,0],"ratio":-1}]}]}' > "$t/joints.json"
run ok "motion negative range/axis/origin/ratio" motion-sweep --joints joints.json a.stl c.stl
for v in nan inf; do run 4 "motion --step-deg $v" motion-sweep --joints joints.json --step-deg "$v" a.stl c.stl; done

# --- check-relations: tolerances (angle_deg in [0, 90], tol_mm/offset_mm >= 0)
mkdir -p "$t/rel/build/positioned"; cp "$t/a.stl" "$t/rel/build/positioned/a.stl"; cp "$t/c.stl" "$t/rel/build/positioned/c.stl"
w() { printf '{"relations":[{"type":"parallel","parts":["a","c"],"normals":[[0,0,1],[0,0,1]],"angle_deg":%s}]}' "$1" > "$t/rel/relations.json"; }
four "relations angle_deg" w check-relations --project-dir rel -- -1 120
w 1; run ok "relations baseline" check-relations --project-dir rel

# --- check-behavior: max_gap, densities, clearance, ground and joint coordinates are checked at load
mkdir -p "$t/beh"
w() { printf '{"bodies":{"a":{"render":["a"]},"b":{"render":["b"]}},"joints":[{"a":"a","b":"b","max_gap":%s}]}' "$1" > "$t/beh/behavior.json"; }
four "behavior max_gap" w check-behavior --project-dir beh -- -0.1 null
w() { printf '{"bodies":{"a":{"render":["a"],"density":%s},"b":{"render":["b"]}},"joints":[{"a":"a","b":"b","max_gap":0.1}]}' "$1" > "$t/beh/behavior.json"; }
four "behavior density" w check-behavior --project-dir beh -- 0 null
w() { printf '{"bodies":{"a":{"render":["a"]},"b":{"render":["b"]}},"joints":[{"a":"a","b":"b","max_gap":0.1}],"clearance":{"default":%s}}' "$1" > "$t/beh/behavior.json"; }
four "behavior clearance.default" w check-behavior --project-dir beh -- -1
w() { printf '{"bodies":{"a":{"render":["a"]},"b":{"render":["b"]}},"joints":[{"a":"a","b":"b","type":"fixed","max_gap":0.1,"at":[0,%s,0]}]}' "$1" > "$t/beh/behavior.json"; }
four "behavior fixed joint at" w check-behavior --project-dir beh -- null
w -2; run ok "behavior negative joint at" check-behavior --project-dir beh

# --- check-fits: a numeric string clearance used to parse and PASS
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
mkdir -p "$t/fit/build/positioned"; sh "$here/../fits/make_stls.sh" "$t/fit/build/positioned" 10.0 10.2 || exit 1
w() { printf '{"contacts":[{"pair":["peg","plate"],"joint_type":"loose_fit","fit":{"peg":"peg","hole":"plate","axis":[0,0,1],"at":[0,0,10],"clearance_mm":%s}}]}' "$1" > "$t/fit/joints.json"; }
four "fits clearance_mm" w check-fits --project-dir fit -- null
w 0.2; run 0 "fits baseline" check-fits --project-dir fit
for v in nan inf -0.1; do run 4 "fits --tol $v" check-fits --project-dir fit --tol="$v"; done

# --- check-fea: case numbers are read before Gmsh runs (a missing Gmsh makes a valid case "not checked", 2)
mkdir -p "$t/fea"; cp "$t/a.stl" "$t/fea/a.stl"; export GMSH=/nonexistent/gmsh
w() { printf '{"cases":[{"name":"c","part":"a.stl","E_mpa":%s,"nu":0.3,"material":"PETG Basic","safety":1,"h_mm":[4,2,1],"fixed":[{"plane":"x","at":0}],"loads":[{"plane":"x","at":10,"force_N":[0,0,-1]}]}]}' "$1" > "$t/fea/fea.json"; }
four "fea E_mpa" w check-fea --project-dir fea -- 0 -210000
w() { printf '{"cases":[{"name":"c","part":"a.stl","E_mpa":210000,"nu":0.3,"material":"PETG Basic","safety":1,"h_mm":[4,2,1],"fixed":[{"plane":"x","at":%s}],"loads":[{"plane":"x","at":10,"force_N":[0,0,-1]}]}]}' "$1" > "$t/fea/fea.json"; }
four "fea selector at" w check-fea --project-dir fea --
w 0; run 2 "fea baseline (Gmsh missing: not checked)" check-fea --project-dir fea
w -5; run 2 "fea negative selector at" check-fea --project-dir fea
unset GMSH

# --- check-drawing --bom: a density string used to fall back to the .scad value, a fastener d string to fail late
mkdir -p "$t/drw/parts" "$t/drw/build"; printf 'LAYOUT = [\n ["plate", [0,0,0]],\n];\n' > "$t/drw/layout.scad"
echo 'cube(10);' > "$t/drw/parts/plate.scad"; cp "$t/a.stl" "$t/drw/build/plate.stl"
w() { printf '{"parts":{"plate":{"material":"PLA","density_g_cm3":%s}}}' "$1" > "$t/drw/drawing.json"; }
four "drawing density_g_cm3" w check-drawing --project-dir drw --build-dir drw/build --drawing drw/drawing.json --bom -- -1 null
w 1.2
d() { printf '{"fasteners":[{"name":"s","d":%s,"length":8}]}' "$1" > "$t/drw/fasteners.json"; }
four "drawing fastener d" d check-drawing --project-dir drw --build-dir drw/build --drawing drw/drawing.json --bom -- 0 -3
rm -f "$t/drw/fasteners.json"; run 0 "drawing baseline" check-drawing --project-dir drw --build-dir drw/build --drawing drw/drawing.json --bom

# --- check-fasteners: every fastener number is checked before the readers default it
w() { printf '{"fasteners":[{"name":"s","start":[5,5,10],"axis":[0,0,-1],"d":3,"length":%s}]}' "$1" > "$t/fasteners.json"; }
four "fasteners length" w check-fasteners --project-dir . --fasteners fasteners.json a.stl -- 0 -8
w() { printf '{"fasteners":[{"name":"s","start":[5,5,10],"axis":[0,0,-1],"d":3,"length":8,"head_d":%s}]}' "$1" > "$t/fasteners.json"; }
four "fasteners head_d" w check-fasteners --project-dir . --fasteners fasteners.json a.stl -- -1
printf '{"fasteners":[{"name":"s","start":[-5,-5,10],"axis":[0,0,-1],"d":3,"length":8,"thread_from":-2}]}' > "$t/fasteners.json"
run ok "fasteners negative start/thread_from" check-fasteners --project-dir . --fasteners fasteners.json a.stl
rm -f "$t/fasteners.json"

# --- check-attachment: tol_mm / min_material_mm used to default or keep NaN
w() { printf '[{"name":"x","part":"a","at":[5,5,5],"min_material_mm":%s}]' "$1" > "$t/att.json"; }
four "attachment min_material_mm" w check-attachment --attachments att.json a.stl -- -1
printf '[{"name":"x","part":"a","at":[-5,-5,-5],"tol_mm":1}]' > "$t/att.json"
run ok "attachment negative at" check-attachment --attachments att.json a.stl

# --- check-bore-reachability: step_mm used to default (string) or go NaN
w() { printf '[{"name":"b","part":"a","start":[5,5,20],"end":[5,5,5],"diameter":2,"step_mm":%s}]' "$1" > "$t/bores.json"; }
four "bore step_mm" w check-bore-reachability --bores bores.json a.stl -- 0 -0.25

# --- check-metal-dfm: numeric strings used to parse
mkdir -p "$t/dfm/build"; cp "$t/a.stl" "$t/dfm/build/blk.stl"
w() { printf '{"parts":{"blk":{"process":"cnc","tool_radius_mm":%s,"tool_length_mm":20}}}' "$1" > "$t/dfm/dfm.json"; }
four "metal-dfm tool_radius_mm" w check-metal-dfm --project-dir dfm -- 0 -1

# --- check-limits: a non-number in limits.lock used to become NaN, so any loosening passed
mkdir -p "$t/lim"; printf '{"contacts":[{"pair":["a","b"],"min_clearance_mm":0.2}]}' > "$t/lim/joints.json"
w() { printf '{"schema":3,"quote":"ok","limits":{"joints.json contact a~b.min_clearance_mm":[%s,"min"]}}' "$1" > "$t/lim/limits.lock"; }
for v in '"nan"' '"0.2"' true null; do w "$v"; run 4 "limits.lock value=$v" check-limits check --project-dir lim; done

# --- CLI flags: syntax for every numeric flag, range where nothing further in checks it
for v in nan inf -inf; do
    run 4 "features --tol $v" check-features --stl a.stl --scad a.stl --tol "$v"
    run 4 "dimensions --abs-tol $v" check-dimensions --stl a.stl --scad a.stl --abs-tol "$v"
    run 4 "subfeature --max-overlap-mm3 $v" check-subfeature-overlap a.stl b.stl --max-overlap-mm3 "$v"
    run 4 "printability --overhang-deg $v" check-printability --stl a.stl --overhang-deg "$v"
    run 4 "assembly --time-budget $v" check-assembly-sequence --project-dir . --time-budget "$v"
done
run 4 "features --tol -0.1" check-features --stl a.stl --scad a.stl --tol -0.1
run 4 "subfeature --max-overlap-mm3 -1" check-subfeature-overlap a.stl b.stl --max-overlap-mm3 -1
run 4 "assembly --clearance -0.1" check-assembly-sequence --project-dir . --clearance -0.1
run 4 "dimensions --fs 0" check-dimensions --stl a.stl --scad a.stl --fs 0
run 4 "export-step --box-mm 0" export-step --output x.step --box-mm 10,0,10
run 4 "printability --overhang-deg 91" check-printability --stl a.stl --overhang-deg 91

[ "$fails" -eq 0 ] || { echo "$fails check(s) failed"; exit 1; }
echo "h1_number_boundary: OK"
exit 0
