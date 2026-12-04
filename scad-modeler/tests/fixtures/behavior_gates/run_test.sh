#!/usr/bin/env bash
# P23 (2026-11-18, INC-2026-11-18-01): assembly behaviour -- holds / moves / stands.
# One project, several behavior.json variants; every gate has a failing case.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
B="$SCAD_CHECK_BIN"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
cp assembly.scad inc.scad "$tmp/"; cd "$tmp"
G="$OLDPWD/good.json"
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
run() { out=$("$B" check-behavior --project-dir . --behavior "$1" "${@:2}" 2>&1); rc=$?; }
edit() {
    case $1 in
        'd["joints"] = [j for j in d["joints"] if j["b"] != "arm"]') cp "$here/behavior_variants/no_arm.json" "$tmp/v.json" ;;
        'd["joints"] = d["joints"][1:]') cp "$here/behavior_variants/detached.json" "$tmp/v.json" ;;
        'd["joints"][1]["max_gap"] = 2.5') cp "$here/behavior_variants/large_gap.json" "$tmp/v.json" ;;
        'd["poses"]["A"] = [0, 45]; d["clearance"]["pairs"] = []') cp "$here/behavior_variants/sweep45.json" "$tmp/v.json" ;;
        'd["poses"]["A"] = [0, 30]; d["clearance"]["pairs"][0]["min"] = 50') cp "$here/behavior_variants/clearance50.json" "$tmp/v.json" ;;
        'd["ground"]["z"] = -8') cp "$here/behavior_variants/ground_minus8.json" "$tmp/v.json" ;;
        'd["ground"]["at"] = {"A": 99}') cp "$here/behavior_variants/ground_unmatched.json" "$tmp/v.json" ;;
        'd["ground"]["at"] = {"A": 0}; d["ground"]["z"] = -8') cp "$here/behavior_variants/ground_at0_minus8.json" "$tmp/v.json" ;;
        'd["stops"] = [{"pose": {"A": 45}, "why": "the column stops the arm"}]') cp "$here/behavior_variants/stop_at45.json" "$tmp/v.json" ;;
        'd["stops"] = [{"pose": {"A": -45}, "why": "claimed stop"}]') cp "$here/behavior_variants/stop_missing.json" "$tmp/v.json" ;;
        'd["stops"] = [{"pose": {"B": 1}, "why": "x"}]') cp "$here/behavior_variants/stop_unknown_pose.json" "$tmp/v.json" ;;
        'd["joints"][0]["a"] = "nope"') cp "$here/behavior_variants/unknown_body.json" "$tmp/v.json" ;;
        *) echo "unknown behavior fixture edit: $1" >&2; return 2 ;;
    esac
}

run "$G"; [ "$rc" -eq 0 ] || die "good: exit $rc, want 0"
grep -q <<< "$out" 'HOLDS: PASS' || die "good: no HOLDS PASS"
grep -q <<< "$out" 'MOVES: PASS' || die "good: no MOVES PASS"
grep -q <<< "$out" 'STANDS: PASS' || die "good: no STANDS PASS"
grep -q <<< "$out" '2 pose' || die "good: pose count not printed"

# Audit A4: a non-ground body pushed below the declared ground plane must fail.
run "$G" -D SINK=30; [ "$rc" -eq 3 ] || die "A4: exit $rc"
grep -q <<< "$out" "column: lowest point z=-25.00 is 20.00 mm below the ground" || die "A4: sunk column not named"

# AC-1 body in no joint
edit 'd["joints"] = [j for j in d["joints"] if j["b"] != "arm"]'; run v.json; [ "$rc" -eq 3 ] || die "AC-1: exit $rc"
grep -q <<< "$out" "arm.*not held" || die "AC-1: arm not named"
# AC-2 floating arm (the rod end that was never modelled)
run "$G" -D GAP=2; [ "$rc" -eq 3 ] || die "AC-2: exit $rc"
grep -q <<< "$out" "post <-> arm.*gap 2.00" || die "AC-2: gap not reported"
# AC-2b a body of two pieces: the far piece is not held even though the post itself is
run "$G" -D STRAY=5; [ "$rc" -eq 3 ] || die "AC-2b: exit $rc"
grep -q <<< "$out" "post: separate piece" || die "AC-2b: stray piece not named"
run "$G" -D CHAIN=1; [ "$rc" -eq 0 ] || die "AC-2b: piece held through the post rejected (exit $rc)"
# AC-3 gap cap
edit 'd["joints"][1]["max_gap"] = 2.5'; run v.json -D GAP=2; [ "$rc" -eq 3 ] || die "AC-3: exit $rc"
grep -q <<< "$out" "bridges it" || die "AC-3: cap message missing"
# AC-4 detached group: post+arm joined to each other, never to the base standing on the ground
edit 'd["joints"] = d["joints"][1:]'; run v.json; [ "$rc" -eq 3 ] || die "AC-4: exit $rc"
grep -q <<< "$out" "detached.*arm" || die "AC-4: detached group not named"
# AC-7 interference inside the sweep (arm hits the column at A=45 only)
edit 'd["poses"]["A"] = [0, 45]; d["clearance"]["pairs"] = []'; run v.json; [ "$rc" -eq 3 ] || die "AC-7: exit $rc"
grep -q <<< "$out" "arm <-> column.*interfere.*A=45" || die "AC-7: interference not at A=45"
# AC-8 clearance under min at one pose
edit 'd["poses"]["A"] = [0, 30]; d["clearance"]["pairs"][0]["min"] = 50'; run v.json; [ "$rc" -eq 3 ] || die "AC-8: exit $rc"
grep -q <<< "$out" "arm <-> column.*< 50" || die "AC-8: clearance not reported"
# AC-9 ground body off the ground
edit 'd["ground"]["z"] = -8'; run v.json; [ "$rc" -eq 3 ] || die "AC-9: exit $rc"
grep -q <<< "$out" "foot.*ground" || die "AC-9: not named"
# AC-9b ground.at that matches no pose is a FAIL, never a vacuous pass
edit 'd["ground"]["at"] = {"A": 99}'; run v.json; [ "$rc" -eq 3 ] || die "AC-9b: exit $rc"
grep -q <<< "$out" "matches no pose" || die "AC-9b: not reported"
edit 'd["ground"]["at"] = {"A": 0}; d["ground"]["z"] = -8'; run v.json; [ "$rc" -eq 3 ] || die "AC-9c: ground.at pose not checked"
# AC-10 mass centre outside the support (a 5x5 foot under one corner of the 40x40 base)
run "$G" -D FOOT=5; [ "$rc" -eq 3 ] || die "AC-10: exit $rc"
grep -q <<< "$out" "mass centre.*outside" || die "AC-10: not reported"
# Stop declarations are checked at the claimed out-of-range pose.
edit 'd["stops"] = [{"pose": {"A": 45}, "why": "the column stops the arm"}]'; run v.json; [ "$rc" -eq 0 ] || die "stops: real stop rejected (exit $rc)"
grep -q <<< "$out" "stop at A=45: arm <-> column meet" || die "stops: real stop not printed"
edit 'd["stops"] = [{"pose": {"A": -45}, "why": "claimed stop"}]'; run v.json; [ "$rc" -eq 3 ] || die "stops: missing stop passed (exit $rc)"
grep -q <<< "$out" "FAIL moves: nothing stops the motion at A=-45" || die "stops: missing stop not named"
edit 'd["stops"] = [{"pose": {"B": 1}, "why": "x"}]'; run v.json; [ "$rc" -eq 4 ] || die "stops: unknown pose key not a usage error (exit $rc)"
# AC-11 usage errors
edit 'd["joints"][0]["a"] = "nope"'; run v.json; [ "$rc" -eq 4 ] || die "AC-11 unknown body: exit $rc"
echo '{' > bad.json; run bad.json; [ "$rc" -eq 4 ] || die "AC-11 bad json: exit $rc"
# cached renders follow an included file: lifting the arm there must re-render and FAIL
echo 'GAP0 = 2;' > inc.scad; run "$G"; [ "$rc" -eq 3 ] || die "cache: include change not seen (exit $rc)"
echo 'GAP0 = 0;' > inc.scad
# AC-11 wiring: validate_scad.sh reports the gate (FAIL here: the floating arm via a broken joint)
V="$SCAD_MODELER_SCRIPTS/validate_scad.sh"
cp "$G" behavior.json; out=$(bash "$V" --all 2>&1)
grep -q <<< "$out" '^CHECK_RESULT behavior=PASS' || die "validate: no behavior=PASS"
edit 'd["joints"][1]["max_gap"] = 5'; cp v.json behavior.json; out=$(bash "$V" --all 2>&1)
grep -q <<< "$out" '^CHECK_RESULT behavior=FAIL' || die "validate: no behavior=FAIL"
rm behavior.json; out=$(bash "$V" --all 2>&1)
grep -q <<< "$out" '^CHECK_RESULT behavior=SKIP' || die "validate: no behavior=SKIP"
exit 0
