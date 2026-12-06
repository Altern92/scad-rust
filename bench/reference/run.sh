#!/bin/sh
# Reference projects: run validate on each correct project and its broken variants, compare
# verdicts and key measured values with the expected ones. See bench/reference/README.md.
# Exit 0 when every case matches, 1 on any mismatch, 4 on usage or setup errors.
set -u

HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO=$(CDPATH= cd -- "$HERE/../.." && pwd)
BIN=${SCAD_CHECK_BIN:-scad-check}
ONLY=
KEEP=
while [ "$#" -gt 0 ]; do
    case $1 in
        --only) shift; [ "$#" -gt 0 ] || { echo 'missing --only name' >&2; exit 4; }; ONLY=$1 ;;
        --keep) shift; [ "$#" -gt 0 ] || { echo 'missing --keep directory' >&2; exit 4; }; KEEP=$1 ;;
        -h|--help) echo 'usage: run.sh [--only PROJECT/VARIANT] [--keep DIR]'; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 4 ;;
    esac
    shift
done
if [ "$BIN" != scad-check ] && [ -x "$BIN" ]; then BIN=$(CDPATH= cd -- "$(dirname -- "$BIN")" && pwd)/$(basename -- "$BIN"); fi

# Checks that must PASS unless a case lists them; any other check may only PASS, SKIP or be ADVISORY.
watched() {
    case $1 in
        plate) echo 'render connectivity dimensions features topology sensitivity' ;;
        enclosure) echo 'render connectivity plan joints behavior attachment collisions relations dimensions features topology sensitivity' ;;
        gear) echo 'render connectivity behavior collisions mechanics dimensions features topology sensitivity' ;;
    esac
}
source_dir() {
    case $1 in
        gear) echo "$REPO/scad-modeler/examples/gear_reduction" ;;
        *) echo "$HERE/$1" ;;
    esac
}

# project/variant | file | literal text | replacement | non-PASS verdicts | values key=expected:tol
# Expected values come from reference_values.py (independent of scad-check); see README.md.
CASES='
plate/ok||||-|bbox_z=4:0.005 holes=11:0 bore_af=11.986:0.002
plate/corner_hole_breaks_edge|parts/plate.scad|x = [corner_inset, plate_l - corner_inset]|x = [corner_inset, 79]|topology=FAIL|holes=9:0
plate/bolt_circle_wrong_pcd|params.scad|bolt_pcd = 30|bolt_pcd = 28|features=FAIL|bolt_offset=1.000:0.005
plate/plate_too_thin|params.scad|plate_t = 4|plate_t = 3|dimensions=FAIL|bbox_z=3:0.005
enclosure/ok||||-|base_bbox_x=68:0.005 coax_offset=0:0.01 ring=14:0
enclosure/lid_lip_interferes|params.scad|lip_gap = 0.2|lip_gap = -0.3|collisions=FAIL behavior=FAIL assembly_sequence=INCONCLUSIVE|pen_depth=0.3:0.01 overlap=97.74:0.5
enclosure/standoff_misses_hole|parts/base.scad|translate([p[0], p[1], floor_t - 0.01])|translate([p[0] + 0.5, p[1], floor_t - 0.01])|relations=FAIL attachment=FAIL|coax_offset=0.5:0.01
enclosure/connector_hits_lid|params.scad|part_h = 10|part_h = 14|analytic_bounds=FAIL render=FAIL connectivity=FAIL behavior=FAIL attachment=INCONCLUSIVE collisions=INCONCLUSIVE relations=INCONCLUSIVE dimensions=SKIP features=SKIP topology=SKIP sensitivity=SKIP|-
enclosure/standoff_wall_thin|params.scad|standoff_d = 6|standoff_d = 3.5|attachment=FAIL|ring=6:0
gear/ok||||-|centre=38.845:0.002 bore_af=4.991:0.002
gear/centre_distance_textbook|params.scad|center_distance = gear_dist(mod=gear_module, teeth1=pinion_teeth, teeth2=spur_teeth, pressure_angle=20);|center_distance = gear_module * (pinion_teeth + spur_teeth) / 2;|mechanics=FAIL collisions=FAIL behavior=FAIL assembly_sequence=INCONCLUSIVE|centre=38.5:0.002
gear/phase_wrong|params.scad|spur_spin = -90 + 180 / spur_teeth;|spur_spin = -90;|collisions=FAIL behavior=FAIL mechanics=FAIL dimensions=FAIL assembly_sequence=INCONCLUSIVE|centre=38.845:0.002
gear/ratio_wrong|joints.json|"ratio": -0.16667|"ratio": -0.2|mechanics=FAIL|centre=38.845:0.002
'

# Last number a key's pattern finds in the validate log.
measure() {
    case $1 in
        bbox_z) re='.*(bbox \[[0-9.]+, [0-9.]+, |Z: expected [0-9.]+ mm, got )([0-9.]+).*' ;;
        holes) re='.*(topology, |through-hole\(s\), found )([0-9]+) .*' ;;
        bore_af) re='.*(Ø12|Ø5) on Z .*across-flats ([0-9.]+) mm.*' ;;
        bolt_offset) re='.*(axis offset )([0-9.]+) mm.*' ;;
        base_bbox_x) re='.*(base\.stl bbox \[)([0-9.]+),.*' ;;
        coax_offset) re='.*(coaxial board ~ base: angle [0-9.]+ deg, offset )([0-9.]+) mm.*' ;;
        ring) re='.*(ring )([0-9]+)/18 solid.*' ;;
        pen_depth) re='.*(base\.stl <-> lid\.stl .*measured penetration depth is )([0-9.]+) mm.*' ;;
        overlap) re='.*(base <-> lid \(joint\): interpenetrate )([0-9.]+) mm3.*' ;;
        centre) re='.*(centre distance pinion<->spur |axes are )([0-9.]+) mm.*' ;;
        *) echo "unknown key $1" >&2; return 1 ;;
    esac
    sed -n -E "s#$re#\\2#p" "$2" | head -n 1
}

replace() { # file old new: replace the first literal occurrence, fail when absent
    OLD=$2 NEW=$3 awk 'BEGIN{done=0} { at=index($0,ENVIRON["OLD"]); if (!done && at) { $0=substr($0,1,at-1) ENVIRON["NEW"] substr($0,at+length(ENVIRON["OLD"])); done=1 } print } END{if (!done) exit 1}' "$1" >"$1.tmp" && mv "$1.tmp" "$1"
}

root=${KEEP:-${TMPDIR:-/tmp}/scad-reference.$$}
mkdir -p "$root" || exit 4
start=$(date +%s)
cases=0; bad=0
while IFS='|' read -r id file old new verdicts values; do
    [ -n "$id" ] || continue
    [ -z "$ONLY" ] || [ "$ONLY" = "$id" ] || continue
    project=${id%%/*}; variant=${id#*/}
    d="$root/$project-$variant"; rm -rf "$d"; cp -R "$(source_dir "$project")" "$d" || exit 4
    rm -rf "$d/build"
    if [ -n "$file" ] && ! replace "$d/$file" "$old" "$new"; then
        printf 'setup error: %s: text not found in %s\n' "$id" "$file" >&2; exit 4
    fi
    log="$d.log"
    (cd "$d" && "$BIN" validate --all >"$log" 2>&1)
    rc=$?
    problems=$(awk -v watched="$(watched "$project")" -v want="$verdicts" '
        BEGIN { n = split(watched, w, " "); for (i = 1; i <= n; i++) want_[w[i]] = "PASS"
                n = split(want, v, " "); for (i = 1; i <= n; i++) if (split(v[i], kv, "=") == 2) want_[kv[1]] = kv[2] }
        /^CHECK_RESULT [a-z_]+=[A-Z]+$/ { sub(/^CHECK_RESULT /, ""); split($0, kv, "="); got[kv[1]] = kv[2] }
        END {
            for (c in want_) if (got[c] != want_[c]) printf " %s=%s(want %s)", c, (c in got ? got[c] : "MISSING"), want_[c]
            for (c in got) if (!(c in want_) && got[c] != "PASS" && got[c] != "SKIP" && got[c] != "ADVISORY") printf " %s=%s(unexpected)", c, got[c]
        }' "$log") || problems=" verdict comparison failed"
    want_rc=0
    case " $verdicts " in *=FAIL*) want_rc=1 ;; *=INCONCLUSIVE*) want_rc=2 ;; esac
    [ "$rc" -eq "$want_rc" ] || problems="$problems exit=$rc(want $want_rc)"
    shown=
    for spec in $values; do
        [ "$spec" = - ] && continue
        key=${spec%%=*}; rest=${spec#*=}; want=${rest%%:*}; tol=${rest#*:}
        got=$(measure "$key" "$log")
        if [ -z "$got" ] || ! awk -v g="$got" -v w="$want" -v t="$tol" 'BEGIN { d = g - w; if (d < 0) d = -d; exit !(d <= t + 1e-9) }'; then
            problems="$problems $key=${got:-MISSING}(want $want±$tol)"
        fi
        shown="$shown $key=${got:-?}"
    done
    cases=$((cases + 1))
    if [ -z "$problems" ]; then
        printf 'ok    %-38s exit %s %s%s\n' "$id" "$rc" "${verdicts}" "$shown"
    else
        bad=$((bad + 1))
        printf 'DIFF  %-38s%s\n' "$id" "$problems"
    fi
done <<EOF
$CASES
EOF

printf '\n%s/%s reference cases match; %s s\n' "$((cases - bad))" "$cases" "$(( $(date +%s) - start ))"
[ -n "$KEEP" ] || rm -rf "$root"
[ "$cases" -gt 0 ] && [ "$bad" -eq 0 ]
