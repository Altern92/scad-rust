#!/usr/bin/env bash
# H3 attack 6: truncated or corrupted cache entries. The part is edited to FAIL (W 20 -> 30); then the
# cached mesh, the render record and the per-checker verdict files are replaced by the PASS-era copies,
# truncated, or filled with garbage. Every case must re-render or re-check and FAIL, never reuse PASS.
set -uo pipefail
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
P="$t/p"; B="$P/build"; mkdir -p "$P/parts"
printf '// EXPECTED_BBOX: [20, 10, 5]\n// EXPECTED_THROUGH_HOLES: 0\ninclude <dims.scad>\ncube([W, 10, 5]);\n' > "$P/parts/plate.scad"
run() { (cd "$P" && SCAD_RECEIPT_KEY="$t/receipt.key" SCAD_MODELER_LOG_DIR="$t/log" "$SCAD_CHECK_BIN" validate --all 2>&1); }
printf 'W = 20;\n' > "$P/parts/dims.scad"
run >/dev/null; out=$(run)
grep -q 'dimensions=PASS' <<< "$out" || die "baseline dimensions not PASS"
grep -q '^VERDICT CACHED: check_dimensions' <<< "$out" || die "warm run did not reuse the verdict cache"
cp -R "$B" "$t/pass"                       # PASS-era mesh, render record, verdict files
printf 'W = 30;\n' > "$P/parts/dims.scad"
fresh() {   # $1 = case; cache is warm for W=30 before the case's corruption is applied
    rm -rf "$B"; run >/dev/null; out=$(run)
    grep -q '^CACHED: build/plate.stl' <<< "$out" || die "$1: W=30 run did not reuse the render cache"
    eval "$2"
    out=$(run)
    grep -q 'dimensions=FAIL' <<< "$out" || die "$1: corrupted entry gave a reused PASS"
    grep -q "${3:-^VERDICT CACHED: check_dimensions}" <<< "$out" && die "$1: corrupted entry was reused"
}
fresh "PASS mesh over the cached one" 'cp "$t/pass/plate.stl" "$B/plate.stl"' '^CACHED: build/plate.stl'
fresh "cached mesh truncated" 'head -c 200 "$t/pass/plate.stl" > "$B/plate.stl"' '^CACHED: build/plate.stl'
fresh "mesh and record rolled back to PASS" 'cp "$t/pass/plate.stl" "$t/pass/.cache/plate.stl" "$B/" && cp "$t/pass/.cache/plate.stl" "$B/.cache/"' '^CACHED: build/plate.stl'
fresh "render record truncated" 'head -c 60 "$B/.cache/plate.stl" > "$t/rec" && mv "$t/rec" "$B/.cache/plate.stl"' '^CACHED: build/plate.stl'
fresh "render record empty" ': > "$B/.cache/plate.stl"' '^CACHED: build/plate.stl'
fresh "verdict files from the PASS run" 'cp "$t/pass/.cache/verdict/"*.json "$B/.cache/verdict/"'
fresh "verdict files truncated" 'for f in "$B"/.cache/verdict/*.json; do head -c 40 "$f" > "$f.cut"; mv "$f.cut" "$f"; done'
fresh "verdict files garbage" 'for f in "$B"/.cache/verdict/*.json; do printf "\\0\\377{" > "$f"; done'
# F-01: keep the current cache key, edit only the verdict, and leave the old MAC in place.
fresh "current-key edited outcome" 'f=$(find "$B/.cache/verdict" -name "check_dimensions_*.json" -print -quit); sed -i.bak "s/\\\"fail\\\"/\\\"pass\\\"/" "$f"; rm -f "$f.bak"' '^VERDICT CACHED: check_dimensions'
# F-01: swap in the PASS-era mesh and edit the signed record hash to match it. The MAC is stale.
fresh "current-key swapped mesh with matching hash" 'cp "$t/pass/plate.stl" "$B/plate.stl"; f="$B/.cache/plate.stl"; old=$(shasum -a 256 "$t/pass/plate.stl" | cut -d" " -f1); new=$(shasum -a 256 "$B/plate.stl" | cut -d" " -f1); sed -i.bak "s/$old/$new/" "$f"; rm -f "$f.bak"' '^CACHED: build/plate.stl'
echo "cache_attack_corrupt_entry: replaced, truncated and garbage cache entries are misses"
