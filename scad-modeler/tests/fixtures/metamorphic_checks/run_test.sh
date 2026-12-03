#!/usr/bin/env bash
# Rigid 3D poses of meshes and declarations must preserve checker reports;
# moving geometry alone must change the strength result.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$here/.."
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
fail=0

mkdir -p "$t/s0/build/positioned"
sh "$here/make_strength.sh" "$t/s0/build/positioned" || exit 1
cp "$root/strength_gates/fasteners.json" "$root/strength_gates/loads.json" "$t/s0/"
"$SCAD_CHECK_BIN" check-strength --project-dir "$t/s0" > "$t/s0.txt" 2>&1
grep -q "STRENGTH: 4 insert" "$t/s0.txt" || { echo "baseline strength run broken"; cat "$t/s0.txt"; exit 1; }

for fixture in fasteners_head_cross_fail fasteners_pass; do
    mkdir -p "$t/$fixture"
    cp "$root/$fixture/block.scad" "$root/$fixture/cover.scad" "$root/$fixture/fasteners.json" "$t/$fixture/"
    (cd "$t/$fixture" && openscad --backend=Manifold --render -o block.stl block.scad >/dev/null 2>&1 &&
        if [ "$fixture" = fasteners_pass ]; then openscad --backend=Manifold --render -D HEAD_HOLE=true -o cover.stl cover.scad >/dev/null 2>&1; else openscad --backend=Manifold --render -o cover.stl cover.scad >/dev/null 2>&1; fi)
    [ -s "$t/$fixture/block.stl" ] && [ -s "$t/$fixture/cover.stl" ] || { echo "$fixture render failed" >&2; exit 1; }
    (cd "$t/$fixture" && "$SCAD_CHECK_BIN" check-fasteners --fasteners fasteners.json block.stl cover.stl > "$t/$fixture.txt" 2>&1)
done

for seed in 1 2 3; do
    sh "$here/transform.sh" "$t/s0" "$t/s$seed" "$seed"
    "$SCAD_CHECK_BIN" check-strength --project-dir "$t/s$seed" > "$t/s$seed.txt" 2>&1
    sh "$here/compare.sh" "$t/s0.txt" "$t/s$seed.txt" >/dev/null || { echo "AC-9 strength, pose $seed differs"; fail=1; }
    for fixture in fasteners_head_cross_fail fasteners_pass; do
        sh "$here/transform.sh" "$t/$fixture" "$t/$fixture.$seed" "$seed"
        (cd "$t/$fixture.$seed" && "$SCAD_CHECK_BIN" check-fasteners --fasteners fasteners.json block.stl cover.stl > "$t/$fixture.$seed.txt" 2>&1)
        sh "$here/compare.sh" "$t/$fixture.txt" "$t/$fixture.$seed.txt" >/dev/null || { echo "AC-9 $fixture, pose $seed differs"; fail=1; }
    done
done

sh "$here/transform.sh" "$t/s0" "$t/neg" 1 --geometry-only
"$SCAD_CHECK_BIN" check-strength --project-dir "$t/neg" > "$t/neg.txt" 2>&1
if sh "$here/compare.sh" "$t/s0.txt" "$t/neg.txt" >/dev/null; then
    echo "AC-9: geometry-only translation gave the same result"; fail=1
fi
exit "$fail"
