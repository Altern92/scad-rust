#!/usr/bin/env bash
# H3 attack 3: a changed -D value. check-fasteners renders purchased bodies from assembly.scad with the
# -D values in fasteners.json; raising the tab by -D TZ leaves the screw head on nothing, so the fresh
# verdict FAILs where the cached tab mesh would PASS. (validate's own -D renders: the Rust test
# validate::render_cache_tests::changed_define_is_a_render_cache_miss.)
set -uo pipefail
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT; cd "$t"
OPENSCAD=${OPENSCAD:-openscad}
die() { echo "$1" >&2; echo "${o:-}" >&2; exit 1; }
mkdir -p build/positioned
printf 'difference(){ cube([20,20,20]); translate([10,10,5]) cylinder(d=2.5, h=16, $fn=24); }\n' > block.scad
"$OPENSCAD" --backend=Manifold --render -o build/positioned/block.stl block.scad >/dev/null 2>&1 || die "block render failed"
cat > assembly.scad <<'S'
MODE = is_undef(MODE) ? "assembly" : MODE;
VIT = is_undef(VIT) ? "" : VIT;
TZ = is_undef(TZ) ? 20 : TZ;
module tab() translate([0, 0, TZ]) difference() { cube([20, 20, 3]); translate([10, 10, -1]) cylinder(d=3.4, h=5, $fn=24); }
if (MODE == "vit" && VIT == "tab") tab();
S
scr='"fasteners":[{"name":"tab M3","start":[10,10,23],"axis":[0,0,-1],"d":3,"length":12,"head_d":5.5,"head_h":2,"thread_from":3,"into":"block","drive_type":"hex_key"}]'
run() { echo '{"purchased":{"tab":{"MODE":"vit","VIT":"tab","TZ":'"$1"'}},'"$scr"'}' > fasteners.json
        o=$("$SCAD_CHECK_BIN" check-fasteners --fasteners fasteners.json 2>&1); r=$?; }
run 20; [ "$r" -eq 0 ] || die "baseline: screw on the purchased tab not PASS (rc $r)"
run 20; [ "$r" -eq 0 ] || die "baseline rerun not PASS (rc $r)"
run 40; [ "$r" -ne 0 ] && grep -q "seats on nothing" <<< "$o" || die "changed -D TZ reused the old tab mesh (rc $r)"
echo "cache_attack_define: changed -D value is a cache miss"
