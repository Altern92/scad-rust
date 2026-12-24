#!/usr/bin/env bash
# H3 attack 2: a library is swapped under the same path (same file name, different content, old mtime):
# a symlinked library directory re-pointed, a file replaced by mv, a library found through OPENSCADPATH,
# and a library outside the project tree used by check-fasteners instances. Each swap makes the part
# FAIL; the stale cached mesh would PASS.
set -uo pipefail
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
lib() { mkdir -p "$1"; printf 'function lib_w() = %s;\n' "$2" > "$1/widths.scad"; touch -t 200001010000 "$1/widths.scad"; }
P="$t/p"; mkdir -p "$P/parts"
run() { (cd "$P" && OPENSCADPATH="$t/libpath" "$SCAD_CHECK_BIN" validate --all 2>&1); }
warm() {   # $1 = case name; two runs, the second must reuse the render and PASS
    rm -rf "$P/build"; run >/dev/null; out=$(run)
    grep -q 'dimensions=PASS' <<< "$out" || die "$1: baseline dimensions not PASS"
    grep -q "$2" <<< "$out" || die "$1: warm run did not show '$2'"
}
swapped() {
    out=$(run)
    grep -q '^CACHED: build/plate.stl' <<< "$out" && die "$1: swapped library served from the render cache"
    grep -q 'dimensions=FAIL' <<< "$out" || die "$1: swapped library did not give the fresh FAIL"
    warm="$out"
    rm -rf "$P/build"
    cold=$(run)
    grep '^CHECK_RESULT ' <<< "$warm" > "$t/warm.verdicts"
    grep '^CHECK_RESULT ' <<< "$cold" > "$t/cold.verdicts"
    cmp -s "$t/warm.verdicts" "$t/cold.verdicts" || die "$1: changed-library warm verdicts differ from cold"
}
part() { printf '// EXPECTED_BBOX: [20, 10, 5]\n// EXPECTED_THROUGH_HOLES: 0\ninclude <%s>\ncube([lib_w(), 10, 5]);\n' "$1" > "$P/parts/plate.scad"; }

# symlinked library directory re-pointed to another version
lib "$P/lib_v1" 20; lib "$P/lib_v2" 30; ln -s lib_v1 "$P/lib"; part ../lib/widths.scad
warm symlink '^CACHED: build/plate.stl'
ln -sfn lib_v2 "$P/lib"; swapped symlink
rm "$P/lib"

# file replaced by mv, the new one dated before the cached mesh
lib "$P/lib_v1" 20; part ../lib_v1/widths.scad
warm mv '^CACHED: build/plate.stl'
lib "$t/new" 30; mv "$t/new/widths.scad" "$P/lib_v1/widths.scad"; swapped mv

# library resolved through OPENSCADPATH: the key resolves it like OpenSCAD and hashes it, so it may be cached
lib "$t/libpath" 20; part widths.scad
warm openscadpath '^CACHED: build/plate.stl'
lib "$t/libpath" 30; swapped openscadpath

# check-fasteners instances: the assembly uses a library outside the project tree
A="$t/a"; mkdir -p "$A"
lib "$t/shared" 0
cat > "$A/assembly.scad" <<'S'
PART = is_undef(PART) ? "" : PART;
use <../shared/widths.scad>
if (PART == "plate") translate([-20, -20, lib_w()]) difference() { cube([40, 40, 5]); translate([20, 20, -1]) cylinder(d=4.4, h=10, $fn=32); }
if (PART == "base") difference() { translate([-20, -20, -20]) cube([40, 40, 20]); translate([0, 0, -30]) cylinder(d=3.3, h=40, $fn=32); }
S
echo '{"instances":["plate","base"],"fasteners":[{"name":"s0","start":[0,0,5],"axis":[0,0,-1],"d":4,"length":16,"head_d":7,"head_h":3,"into":"base","thread_from":5,"drive_type":"hex_key"}]}' > "$A/f.json"
fasten() { out=$(cd "$A" && "$SCAD_CHECK_BIN" check-fasteners --fasteners f.json 2>&1); r=$?; }
fasten; [ "$r" -eq 0 ] || die "fasteners: baseline (plate on the base) not PASS (rc $r)"
lib "$t/shared" 30   # the plate now floats 30 mm above the base
fasten; [ "$r" -eq 3 ] && grep -q "head seats on nothing" <<< "$out" || die "fasteners: swapped library did not produce the expected unseated-head FAIL (rc $r)"
echo "cache_attack_library_swap: swapped libraries are cache misses"
