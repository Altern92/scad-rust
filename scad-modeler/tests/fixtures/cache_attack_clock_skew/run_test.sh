#!/usr/bin/env bash
# H3 attack 5: clock skew. An edit that turns PASS into FAIL is dated in the past, or the cached mesh is
# dated in the future, with touch -t (no sleeps). Neither the validate render cache nor the
# check-fasteners instance renders may treat the old mesh as fresh: fresh verdict FAIL, stale PASS.
set -uo pipefail
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
past=200001010000; future=209901010000

# validate: per-part render cache
P="$t/p"; mkdir -p "$P/parts"
printf 'W = 20;\n' > "$P/parts/dims.scad"
printf '// EXPECTED_BBOX: [20, 10, 5]\n// EXPECTED_THROUGH_HOLES: 0\ninclude <dims.scad>\ncube([W, 10, 5]);\n' > "$P/parts/plate.scad"
run() { (cd "$P" && "$SCAD_CHECK_BIN" validate --all 2>&1); }
for skew in past future; do
    printf 'W = 20;\n' > "$P/parts/dims.scad"
    run >/dev/null
    out=$(run)
    grep -q 'dimensions=PASS' <<< "$out" || die "validate $skew: baseline dimensions not PASS"
    grep -q '^CACHED: build/plate.stl' <<< "$out" || die "validate $skew: warm run did not reuse the render cache"
    printf 'W = 30;\n' > "$P/parts/dims.scad"
    if [ "$skew" = past ]; then touch -t "$past" "$P"/parts/*.scad
    else touch -t "$future" "$P"/build/plate.stl "$P"/build/.cache/*; fi
    out=$(run)
    grep -q '^CACHED: build/plate.stl' <<< "$out" && die "validate $skew: edit served from the render cache"
    grep -q 'dimensions=FAIL' <<< "$out" || die "validate $skew: edit did not give the fresh FAIL"
done

# check-fasteners: instances rendered from assembly.scad into build/positioned
A="$t/a"; mkdir -p "$A"
cat > "$A/assembly.scad" <<'S'
PART = is_undef(PART) ? "" : PART;
include <dims.scad>
if (PART == "plate") translate([-20, -20, Z]) difference() { cube([40, 40, 5]); translate([20, 20, -1]) cylinder(d=4.4, h=10, $fn=32); }
if (PART == "base") difference() { translate([-20, -20, -20]) cube([40, 40, 20]); translate([0, 0, -30]) cylinder(d=3.3, h=40, $fn=32); }
S
echo '{"instances":["plate","base"],"fasteners":[{"name":"s0","start":[0,0,5],"axis":[0,0,-1],"d":4,"length":16,"head_d":7,"head_h":3,"into":"base","thread_from":5,"drive_type":"hex_key"}]}' > "$A/f.json"
fasten() { out=$(cd "$A" && "$SCAD_CHECK_BIN" check-fasteners --fasteners f.json 2>&1); r=$?; }
for skew in past future; do
    rm -rf "$A/build"
    printf 'Z = 0;\n' > "$A/dims.scad"
    fasten; [ "$r" -eq 0 ] || die "fasteners $skew: baseline (plate on the base) not PASS (rc $r)"
    printf 'Z = 30;\n' > "$A/dims.scad"   # plate floats 30 mm above the base: the screw head holds nothing
    if [ "$skew" = past ]; then touch -t "$past" "$A"/*.scad
    else touch -t "$future" "$A"/build/positioned/*.stl; fi
    fasten; [ "$r" -eq 3 ] && grep -q "head seats on nothing" <<< "$out" || die "fasteners $skew: moved plate did not produce the expected unseated-head FAIL (rc $r)"
done
echo "cache_attack_clock_skew: past-dated edits and future-dated meshes are cache misses"
