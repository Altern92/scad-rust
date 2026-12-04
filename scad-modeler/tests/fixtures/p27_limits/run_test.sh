#!/usr/bin/env bash
# P27 / AC-12 (Fable calculation audit): a limit written AFTER approval that overrides a locked or implicit
# default, a changed force direction, a coarser motion step or narrower range all FAIL as loosened
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
L="check-limits"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT; cd "$tmp"
fail=0
base() {
echo '{"bodies": {"a": {"render": [{"MODE": "part", "PART": "a"}]}, "b": {"render": [{"MODE": "part", "PART": "b"}]}, "c": {"render": [{"MODE": "part", "PART": "c"}]}}, "joints": [{"a": "a", "b": "b", "max_gap": 0.3, "why": "x"}], "clearance": {"default": 1.5}, "ground": {"z": 0, "bodies": ["a"]}}' > behavior.json
echo '{"contacts": [{"pair": ["a", "b"], "joint_type": "touching"}], "motion": [{"id": "m", "range_deg": [0, 90], "step_deg": 2, "drivers": [{"part": "a", "axis": [0, 0, 1], "origin": [0, 0, 0], "ratio": -1.0}, {"part": "b", "ratio": 1.0}]}]}' > joints.json
echo '{"cases": [{"name": "c", "part": "bar", "support": [0, 0, 0], "at": [50, 0, 0], "force_N": [0, 0, 45]}]}' > loads.json
}
base; "$SCAD_CHECK_BIN" "$L" approve --quote "test approval" >/dev/null 2>&1 || { echo "approve failed" >&2; exit 1; }
o=$("$SCAD_CHECK_BIN" "$L" check 2>&1); [ $? -eq 0 ] || { echo "baseline: unchanged project must pass: $o" >&2; fail=1; }
t() {
    label=$1; edit=$2; file=$3
    base
    case "$edit" in
        pair) sed 's/"default": 1.5/"default": 1.5, "pairs": [{"a":"a","b":"c","min":0.0}]/' "$file" > "$file.tmp" ;;
        ground) sed 's/"z": 0/"z": 0, "tol": 50/' "$file" > "$file.tmp" ;;
        interference) sed 's/"joint_type": "touching"/"joint_type": "touching", "expected_interference_mm": [0,5.0]/' "$file" > "$file.tmp" ;;
        force) sed 's/"force_N": \[0, 0, 45\]/"force_N": [45, 0, 0]/' "$file" > "$file.tmp" ;;
        step) sed 's/"step_deg": 2/"step_deg": 90/' "$file" > "$file.tmp" ;;
        range) sed 's/"range_deg": \[0, 90\]/"range_deg": [0, 1]/' "$file" > "$file.tmp" ;;
        teeth) sed 's/"ratio": -1.0/"ratio": -1.0, "teeth": 20/' "$file" > "$file.tmp" ;;
        ratio) sed 's/"ratio": -1.0/"ratio": -0.001/' "$file" > "$file.tmp" ;;
        driver) printf '%s\n' '{"contacts":[{"pair":["a","b"],"joint_type":"touching"}],"motion":[{"id":"m","range_deg":[0,90],"step_deg":2,"drivers":[{"part":"a","axis":[0,0,1],"origin":[0,0,0],"ratio":-1.0}]}]}' > "$file.tmp" ;;
        axis) sed 's/"axis": \[0, 0, 1\]/"axis": [1, 0, 0]/' "$file" > "$file.tmp" ;;
        contact) sed 's/"pair": \["a", "b"\], "joint_type": "touching"/"pair": ["a", "b"], "joint_type": "touching"}, {"pair": ["a", "c"]/' "$file" > "$file.tmp" ;;
    esac
    mv "$file.tmp" "$file"
    o=$("$SCAD_CHECK_BIN" "$L" check 2>&1); r=$?
    [ $r -eq 3 ] || { echo "AC-12: $label not caught (rc $r): $o" >&2; fail=1; }
}
t "clearance pair below the locked default" pair behavior.json
t "ground.tol above the implicit 0.5" ground behavior.json
t "interference hi above the implicit 0" interference joints.json
t "force direction changed" force loads.json
t "coarser motion step" step joints.json
t "narrower motion range" range joints.json
# P27b (Fable review of P27): driver and contact loosenings
t "teeth added" teeth joints.json
t "ratio made tiny" ratio joints.json
t "driver dropped" driver joints.json
t "axis moved" axis joints.json
t "new contact" contact joints.json
base; sed 's/"step_deg": 2/"step_deg": 2, "min_clearance_mm": 0.5/' joints.json > joints.tmp; mv joints.tmp joints.json
"$SCAD_CHECK_BIN" "$L" approve --quote "test approval" >/dev/null 2>&1
sed 's/"joint_type": "touching"/"joint_type": "touching", "min_clearance_mm": 0.0/' joints.json > joints.tmp; mv joints.tmp joints.json
o=$("$SCAD_CHECK_BIN" "$L" check 2>&1); [ $? -eq 3 ] || { echo "P27b: contact clearance 0 under an approved 0.5 not caught: $o" >&2; fail=1; }
base; "$SCAD_CHECK_BIN" "$L" approve --quote "test approval" >/dev/null 2>&1
base; sed 's/"force_N": \[0, 0, 45\]/"force_N": [0.0, -0.0, 45]/' loads.json > loads.tmp; mv loads.tmp loads.json
o=$("$SCAD_CHECK_BIN" "$L" check 2>&1); [ $? -eq 0 ] || { echo "P27b: -0.0 read as a new force direction: $o" >&2; fail=1; }
base; sed '/"schema"[[:space:]]*:/d' limits.lock > limits.tmp; mv limits.tmp limits.lock
o=$("$SCAD_CHECK_BIN" "$L" check 2>&1); grep -q "approved before schema" <<< "$o" || { echo "P27b: old lock not flagged: $o" >&2; fail=1; }
"$SCAD_CHECK_BIN" "$L" approve --quote "test approval" >/dev/null 2>&1
base; sed 's/"default": 1.5/"default": 1.5, "pairs": [{"a":"a","b":"c","min":3.0}]/' behavior.json > behavior.tmp; mv behavior.tmp behavior.json
o=$("$SCAD_CHECK_BIN" "$L" check 2>&1); [ $? -eq 0 ] || { echo "AC-12: a TIGHTER new pair (3.0 > 1.5) was failed: $o" >&2; fail=1; }
exit $fail
