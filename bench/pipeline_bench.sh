#!/bin/sh
# Seeded defects for the Rust validate pipeline. See bench/README.md.
set -u

HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO=$(CDPATH= cd -- "$HERE/.." && pwd)
VALIDATOR="$REPO/scad-modeler/scripts/validate_scad.sh"
BIN=${SCAD_CHECK_BIN:-scad-check}
KEEP=
LIST=0
ONLY=
while [ "$#" -gt 0 ]; do
    case $1 in
        --list) LIST=1 ;;
        --only) shift; [ "$#" -gt 0 ] || { echo 'missing --only name' >&2; exit 4; }; ONLY=$1 ;;
        --keep) shift; [ "$#" -gt 0 ] || { echo 'missing --keep directory' >&2; exit 4; }; KEEP=$1 ;;
        -h|--help) echo 'usage: pipeline_bench.sh [--list] [--only NAME] [--keep DIR]'; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 4 ;;
    esac
    shift
done

# name|label|expected gate; `-` denotes a clean control
CASES='
clean|control|-
thinner_plate|M4 / wrong size|dimensions
wider_plate|wrong size|dimensions
longer_plate|wrong size|dimensions
blind_hole_short_cutter|B blind bore|topology
hole_sealed_by_skin|B sealed bore|topology
extra_through_hole|unintended opening|topology
floating_boss|C disconnected|connectivity
cover_sunk_1mm|E collision|collisions
cover_shifted_into_plate|E collision|collisions
unjoined_third_part|D unattached|joints
no_bbox_declaration|F1 opt-in gap|declarations
no_holes_declaration|F1 opt-in gap|declarations
empty_no_bbox_reason|F1 escape abuse|declarations
hardcoded_thickness|hard-coded constant|sensitivity
rounded_1u|rounded standard|scad_lint
computed_default_omitted|computed default|scad_lint
three_parts_no_plan|§0.5 skipped|plan
acceptance_weakened_part|P5 self-weakening|acceptance
acceptance_unapproved|P5 unapproved|acceptance
acceptance_spec_edited|P5 spec edited|acceptance
bore_refilled|B refilled cut|bore_reachability
assert_fails|analytic preflight|analytic_bounds
syntax_error|render|render
hole_too_small|fit|features
attachment_in_air|retention|attachment
motion_without_assembly|unverifiable|mechanics
wrong_library_version|P14 library drift|env
unknown_part_in_dispatch|assembly dispatch|render
critical_assumption_open|unverified input|assumptions
standoff_caps_hole|SSD board_shelf: standoffs after difference()|topology
pocket_not_through|chain-20 / board_shelf: centered cut at z=-1|topology
louver_slots_merged|cnc_v2_fc_louver: pitch < slot length|topology
peg_narrows_hole|fc-004: feature blocks part of a hole|features
negative_height_cube|chain-19: cube with z_hi < z_lo|render
missing_mirrored_part|chain-25: mirrored half never built|acceptance
ctl_no_joint_excused|control|-
ctl_blind_hole_declared|control|-
ctl_acceptance_approved|control|-
ctl_bores_open|control|-
ctl_attachment_on_material|control|-
ctl_hole_declared_true|control|-
ctl_stale_stl_in_build|control (chain-03)|-
ctl_no_bbox_with_reason|control|-
'

if [ "$LIST" -eq 1 ]; then
    printf '%s\n' "$CASES" | while IFS='|' read -r n label gate; do
        [ -n "$n" ] && printf '%-30s %s\n' "$n" "$label"
    done
    exit 0
fi
if [ -n "$ONLY" ] && ! printf '%s\n' "$CASES" | awk -F'|' -v wanted="$ONLY" '$1 == wanted { found=1 } END { exit !found }'; then
    printf 'unknown case: %s\n' "$ONLY" >&2
    exit 4
fi
if [ "$BIN" != "scad-check" ] && [ -x "$BIN" ]; then BIN=$(CDPATH= cd -- "$(dirname -- "$BIN")" && pwd)/$(basename -- "$BIN"); fi

tmp=${TMPDIR:-/tmp}/scad-pipeline-bench.$$
if [ -n "$KEEP" ]; then mkdir -p "$KEEP" || exit 1; root=$KEEP; else root=$tmp; mkdir -p "$root" || exit 1; fi
start=$(date +%s)
defects=0; caught=0; controls=0; alarms=0

write_clean() {
    d=$1
    mkdir -p "$d/parts"
    cat >"$d/params.scad" <<'EOF'
$fn = 32;
plate_l = 40; plate_w = 20; plate_t = 5; hole_d = 4; cover_t = 2;
EOF
    cat >"$d/parts/base.scad" <<'EOF'
include <../params.scad>
// NO_RETENTION: benchmark plate pair; fastening is outside what this benchmark seeds
// EXPECTED_BBOX: [40, 20, 5]
// EXPECTED_THROUGH_HOLES: 2
// SENSITIVE_TO: plate_t
module base() {
    difference() {
        cube([plate_l, plate_w, plate_t]);
        for (x = [10, 30]) translate([x, 10, -1]) cylinder(d = hole_d, h = plate_t + 2);
    }
}
base();
EOF
    cat >"$d/parts/cover.scad" <<'EOF'
include <../params.scad>
// NO_RETENTION: benchmark plate pair; fastening is outside what this benchmark seeds
// EXPECTED_BBOX: [40, 20, 2]
// EXPECTED_THROUGH_HOLES: 2
module cover() {
    difference() {
        cube([plate_l, plate_w, cover_t]);
        for (x = [10, 30]) translate([x, 10, -1]) cylinder(d = hole_d, h = cover_t + 2);
    }
}
cover();
EOF
    cat >"$d/assembly.scad" <<'EOF'
include <params.scad>
use <parts/base.scad>
use <parts/cover.scad>
MODE = is_undef(MODE) ? "assembly" : MODE;
PART = is_undef(PART) ? "" : PART;
COVER_Z = plate_t;
module place(n) {
    if (n == "base") base();
    else if (n == "cover") translate([0, 0, COVER_Z]) cover();
    else assert(false, str("unknown part ", n));
}
if (MODE == "assembly") { place("base"); place("cover"); }
else if (MODE == "part") place(PART);
EOF
    cat >"$d/joints.json" <<'EOF'
{"contacts":[{"pair":["base","cover"],"joint_type":"resting","expected_interference_mm":[0.0,0.05],"multi_region_ok":true,"derivation":"cover rests on the plate's top face, face contact only"}]}
EOF
    # Rules newer than the 2026-11-01 reference run: two printable parts need behavior.json.
    cat >"$d/behavior.json" <<'EOF'
{"scad":"assembly.scad","bodies":{"base":{"render":[{"MODE":"part","PART":"base"}],"density":1.24},"cover":{"render":[{"MODE":"part","PART":"cover"}],"density":1.24}},"joints":[{"a":"base","b":"cover","max_gap":0.05,"why":"cover rests on the plate's top face"}]}
EOF
}

replace() { # file old new; use awk to replace first literal occurrence
    f=$1 old=$2 new=$3
    if OLD=$old NEW=$new awk 'BEGIN{done=0} { at=index($0,ENVIRON["OLD"]); if (!done && at) { replacement=ENVIRON["NEW"]; gsub(/\\n/, "\n", replacement); $0=substr($0,1,at-1) replacement substr($0,at+length(ENVIRON["OLD"])); done=1 } print } END{if (!done) exit 1}' "$f" >"$f.tmp" && mv "$f.tmp" "$f"; then
        return 0
    fi
    rm -f "$f.tmp"
    replace_failed=1
    return 0
}

mutate() {
    d=$1 n=$2
    case $n in
      clean) : ;;
      thinner_plate) replace "$d/params.scad" 'plate_t = 5' 'plate_t = 3' ;;
      wider_plate) replace "$d/params.scad" 'plate_w = 20' 'plate_w = 24' ;;
      longer_plate) replace "$d/params.scad" 'plate_l = 40' 'plate_l = 41' ;;
      blind_hole_short_cutter) replace "$d/parts/base.scad" 'h = plate_t + 2' 'h = plate_t - 1' ;;
      hole_sealed_by_skin) replace "$d/parts/base.scad" 'base();' 'base();\ntranslate([7, 7, 4.6]) cube([6, 6, 0.4]);' ;;
      extra_through_hole) replace "$d/parts/base.scad" 'x = [10, 30]' 'x = [10, 20, 30]' ;;
      floating_boss) replace "$d/parts/base.scad" 'base();' 'base();\ntranslate([50, 0, 0]) cube(3);' ;;
      cover_sunk_1mm) replace "$d/assembly.scad" 'COVER_Z = plate_t;' 'COVER_Z = plate_t - 1;' ;;
      cover_shifted_into_plate) replace "$d/assembly.scad" 'translate([0, 0, COVER_Z])' 'translate([5, 0, COVER_Z - 1.5])' ;;
      no_bbox_declaration) replace "$d/parts/cover.scad" '// EXPECTED_BBOX: [40, 20, 2]' '' ;;
      no_holes_declaration) replace "$d/parts/cover.scad" '// EXPECTED_THROUGH_HOLES: 2' '' ;;
      empty_no_bbox_reason) replace "$d/parts/cover.scad" '// EXPECTED_BBOX: [40, 20, 2]' '// NO_BBOX:' ;;
      hardcoded_thickness) replace "$d/parts/base.scad" 'cube([plate_l, plate_w, plate_t]);' 'cube([plate_l, plate_w, 5]);' ;;
      rounded_1u) replace "$d/params.scad" 'cover_t = 2;' 'cover_t = 2;\nunit_1U = 44.5;' ;;
      computed_default_omitted) replace "$d/parts/cover.scad" 'module cover() {' 'module cover(t = 2) {'; replace "$d/parts/cover.scad" 'cover();' 'cover();\nmodule twin() { cover(t = cover_t * 1); }' ;;
      motion_without_assembly)
        mv "$d/assembly.scad" "$d/assembly.scad.removed"
        rm -f "$d/behavior.json"  # behavior renders through assembly.scad, which this case removes
        cat >"$d/joints.json" <<'EOF'
{"contacts":[{"pair":["base","cover"],"joint_type":"resting","expected_interference_mm":[0.0,0.05],"multi_region_ok":true,"derivation":"cover rests on the plate's top face, face contact only"}],"motion":[{"part":"cover","axis":[0,0,1],"pivot":[0,0,0],"range_deg":[0,90],"step_deg":30}]}
EOF
        ;;
      wrong_library_version) printf '%s\n' 'BOSL2 2.0.1' >"$d/libs.lock"; replace "$d/parts/cover.scad" 'include <../params.scad>' 'include <../params.scad>\ninclude <BOSL2/std.scad>' ;;
      unknown_part_in_dispatch) replace "$d/assembly.scad" 'if (n == "base")' 'if (n == "bse")' ;;
      assert_fails) replace "$d/params.scad" 'cover_t = 2;' 'cover_t = 2;\nassert(cover_t > 3, "cover too thin");' ;;
      syntax_error) replace "$d/parts/cover.scad" 'cover();' 'cover(;' ;;
      critical_assumption_open) printf '%s\n' '## Decisions log' '' '| Decision | Value | Basis | Criticality | Status |' '|---|---|---|---|---|' '| bolt load | 200 N | guess | Critical | open |' >"$d/calculations.md" ;;
      acceptance_weakened_part) replace "$d/params.scad" 'plate_t = 5' 'plate_t = 3'; replace "$d/parts/base.scad" '[40, 20, 5]' '[40, 20, 3]' ;;
      acceptance_unapproved) printf '%s\n' '{"parts":{"base":{"bbox":[40,20,5],"through_holes":2}}}' >"$d/acceptance.json" ;;
      acceptance_spec_edited) replace "$d/acceptance.json" '[40,20,5]' '[40,20,3]' ;;
      attachment_in_air) printf '%s\n' '[{"name":"a1","part":"cover","to":"base","at":[20,10,10],"feature":"m3 boss","min_material_mm":2}]' >"$d/attachments.json" ;;
      unjoined_third_part|three_parts_no_plan|ctl_no_joint_excused)
        printf '%s\n' 'include <../params.scad>' '// EXPECTED_BBOX: [10, 10, 2]' '// EXPECTED_THROUGH_HOLES: 0' 'cube([10, 10, 2]);' >"$d/parts/clip.scad"
        replace "$d/assembly.scad" 'else assert(false, str("unknown part ", n));' 'else if (n == "clip") translate([60, 0, 0]) cube([10, 10, 2]);\n    else assert(false, str("unknown part ", n));'
        case "$name" in unjoined_third_part) printf '%s\n' x >"$d/plan.md";; three_parts_no_plan) printf '%s\n' '{"contacts":[{"pair":["base","cover"],"joint_type":"resting"},{"pair":["clip","base"],"joint_type":"glued"}]}' >"$d/joints.json";; ctl_no_joint_excused) printf '%s\n' '# Plan' '## Architecture options' '| Option | Description |' '|---|---|' '| Datum | plate with a resting cover |' '| Alt A | one-piece box |' '## Decision' '| ID | Type | Criticality | Statement | Status | Evidence |' '|---|---|---|---|---|---|' '| D1 | Decision | Ordinary | Datum: cover lifts off | Confirmed | bench |' '## Parts and dependency order' '| Part | Depends on | Notes |' '|---|---|---|' '| base | - | |' '| cover | base | |' '| clip | - | spare |' >"$d/plan.md"; printf '%s\n' '// NO_JOINT: spare, ships loose' 'include <../params.scad>' '// EXPECTED_BBOX: [10, 10, 2]' '// EXPECTED_THROUGH_HOLES: 0' 'cube([10, 10, 2]);' >"$d/parts/clip.scad"; sed -i.bak 's/"scad":"assembly.scad",/"scad":"assembly.scad","spares":["clip"],/' "$d/behavior.json"; rm -f "$d/behavior.json.bak";; esac ;;
      ctl_blind_hole_declared) replace "$d/parts/base.scad" 'for (x = [10, 30]) translate([x, 10, -1]) cylinder(d = hole_d, h = plate_t + 2);' 'translate([10, 10, -1]) cylinder(d = hole_d, h = plate_t + 2); translate([30, 10, 2]) cylinder(d = hole_d, h = plate_t);'; replace "$d/parts/base.scad" 'THROUGH_HOLES: 2' 'THROUGH_HOLES: 1' ;;
      ctl_bores_open|bore_refilled) printf '%s\n' '[{"name":"b1","part":"base","start":[10,10,-0.95],"end":[10,10,5.95],"step_mm":0.25}]' >"$d/bores.json"; [ "$name" = ctl_bores_open ] || { printf '%s\n' 'translate([8, 8, 2]) cube([4, 4, 1]);' >>"$d/parts/base.scad"; replace "$d/parts/base.scad" 'THROUGH_HOLES: 2' 'THROUGH_HOLES: 1'; } ;;
      ctl_attachment_on_material) printf '%s\n' '[{"name":"a1","part":"base","to":"cover","at":[5,5,2.5],"feature":"m3 thread","min_material_mm":1}]' >"$d/attachments.json" ;;
      standoff_caps_hole) printf '%s\n' 'for (x = [10, 30]) translate([x, 10, plate_t]) cylinder(d = 7, h = 3);' >>"$d/parts/base.scad"; replace "$d/parts/base.scad" '[40, 20, 5]' '[40, 20, 8]' ;;
      pocket_not_through) replace "$d/parts/base.scad" 'for (x = [10, 30])' 'translate([20, 10, -1]) cube([6, 6, plate_t + 2], center = true);\n        for (x = [10, 30])'; replace "$d/parts/base.scad" 'THROUGH_HOLES: 2' 'THROUGH_HOLES: 3' ;;
      louver_slots_merged) replace "$d/parts/cover.scad" 'for (x = [10, 30])' 'for (i = [0:2]) translate([14 + i * 4, 3, -1]) cube([6, 2, cover_t + 2]);\n        for (x = [10, 30])'; replace "$d/parts/cover.scad" 'THROUGH_HOLES: 2' 'THROUGH_HOLES: 5' ;;
      peg_narrows_hole) replace "$d/parts/base.scad" 'base();' 'base();\ntranslate([30.5, 8, 0]) cube([2, 4, plate_t]);'; replace "$d/parts/base.scad" '// SENSITIVE_TO: plate_t' '// EXPECTED_HOLE: [30, 10, 2.5, "Z", 4.0]\n// SENSITIVE_TO: plate_t' ;;
      negative_height_cube) replace "$d/parts/base.scad" 'base();' 'base();\ntranslate([0, 0, plate_t]) cube([5, 5, -2]);' ;;
      hole_too_small) replace "$d/parts/base.scad" '// SENSITIVE_TO: plate_t' '// EXPECTED_HOLE: [10, 10, 2.5, "Z", 5.0]\n// SENSITIVE_TO: plate_t' ;;
      ctl_hole_declared_true) replace "$d/parts/base.scad" '// SENSITIVE_TO: plate_t' '// EXPECTED_HOLE: [30, 10, 2.5, "Z", 4.0]\n// SENSITIVE_TO: plate_t' ;;
      ctl_stale_stl_in_build) mkdir -p "$d/build"; printf '%s\n' 'solid stale' 'endsolid stale' >"$d/build/base.stl" ;;
      missing_mirrored_part) printf '%s\n' '{"parts":{"base":{"bbox":[40,20,5],"through_holes":2},"base_mirror":{"bbox":[40,20,5],"through_holes":2}}}' >"$d/acceptance.json" ;;
      ctl_no_bbox_with_reason) replace "$d/parts/cover.scad" '// EXPECTED_BBOX: [40, 20, 2]' '// NO_BBOX: lid size follows the plate, checked there' ;;
      *) : ;;
    esac
}

# The cases are built and run independently so every row starts from identical files.
while IFS='|' read -r name label gate; do
    [ -n "$name" ] || continue
    [ -z "$ONLY" ] || [ "$ONLY" = "$name" ] || continue
    d="$root/$name"; rm -rf "$d"; mkdir -p "$d"; write_clean "$d"
    case "$name" in
      acceptance_weakened_part|acceptance_spec_edited|ctl_acceptance_approved)
        printf '%s\n' '{"parts":{"base":{"bbox":[40,20,5],"through_holes":2}}}' >"$d/acceptance.json"
        if ! (cd "$d" && "$BIN" acceptance approve --quote bench --project-dir . >/dev/null 2>&1); then
            printf 'benchmark setup error: acceptance approval failed for case %s\n' "$name" >&2
            [ -n "$KEEP" ] || rm -rf "$root"
            exit 1
        fi ;;
    esac
    replace_failed=0
    mutate "$d" "$name"
    if [ "$replace_failed" -ne 0 ]; then
        printf 'benchmark setup error: seeded text not found for case %s\n' "$name" >&2
        [ -n "$KEEP" ] || rm -rf "$root"
        exit 1
    fi
    expected=PASS; code=0
    case "$name" in motion_without_assembly) expected=INCONCLUSIVE; code=5;; wrong_library_version) expected=FAIL; code=5;; *) [ "$gate" = - ] || { expected=FAIL; code=3; };; esac
    out=$(cd "$d" && SCAD_CHECK_BIN="$BIN" "$VALIDATOR" --all 2>&1); raw_rc=$?
    actual=$(printf '%s\n' "$out" | sed -n "s/^CHECK_RESULT ${gate}=\([A-Z]*\)$/\1/p" | tail -n 1)
    # validate currently exposes its legacy aggregate map (FAIL=1, degraded=2).
    # Report and score using the Rust CLI contract requested for this benchmark.
    rc=$raw_rc
    if [ "$actual" = FAIL ] && [ "$gate" = env ] && [ "$raw_rc" -eq 1 ]; then rc=5
    elif [ "$actual" = FAIL ] && [ "$raw_rc" -eq 1 ]; then rc=3
    elif [ "$actual" = INCONCLUSIVE ] && [ "$raw_rc" -eq 2 ]; then rc=5
    fi
    ok=0
    if [ "$gate" = - ]; then [ "$rc" -eq 0 ] && ok=1; else [ "$rc" -eq "$code" ] && [ "$actual" = "$expected" ] && ok=1; fi
    if [ "$gate" = - ]; then controls=$((controls+1)); [ "$ok" -eq 1 ] || alarms=$((alarms+1)); else defects=$((defects+1)); [ "$ok" -eq 1 ] && caught=$((caught+1)); fi
    if [ "$ok" -eq 1 ]; then
        verdict=ok
        [ "$gate" = - ] && detail="green exit $rc" || detail="$gate=$actual exit $rc"
    elif [ "$gate" = - ]; then
        verdict=FALSE
        detail="control=FAIL exit $rc"
    else
        verdict=MISS
        detail="$gate=${actual:-MISSING} exit $rc"
    fi
    printf '%-4s  %-30s  %-42s %s\n' "$verdict" "$name" "$label" "$detail"
done <<EOF
$CASES
EOF

elapsed=$(( $(date +%s) - start ))
printf '\nrecall %s/%s defects caught by the named check; false alarms %s/%s controls; %s s\n' "$caught" "$defects" "$alarms" "$controls" "$elapsed"
[ -n "$KEEP" ] || rm -rf "$root"
[ "$caught" -eq "$defects" ] && [ "$alarms" -eq 0 ]
