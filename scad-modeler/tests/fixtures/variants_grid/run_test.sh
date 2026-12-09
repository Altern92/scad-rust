#!/usr/bin/env bash
# v1.7 variants: a grid over `wall` where wall=1 breaks the declared bbox and wall=2 meets it.
# Real OpenSCAD renders each variant with `-D wall=...`; the report must name the blocking check.
set -uo pipefail
BIN="${SCAD_CHECK_BIN:-scad-check}"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
P="$tmp/p"; mkdir -p "$P/parts"
printf '// EXPECTED_BBOX: [2, 10, 10]\n// EXPECTED_THROUGH_HOLES: 0\nwall = 2;\ncube([wall, 10, 10]);\n' > "$P/parts/a.scad"
printf '{"params": {"wall": [1, 2]}, "max_variants": 4}\n' > "$tmp/grid.json"
out=$("$BIN" variants --project "$P" --grid "$tmp/grid.json" --out "$tmp/report.json" 2>&1); rc=$?
[ "$rc" = 0 ] || die "one variant passes: expected exit 0, got $rc"
python3 - "$tmp/report.json" <<'PY' || die "report content"
import json, sys
r = json.load(open(sys.argv[1]))
v = {str(x["overrides"]["wall"]): x for x in r["variants"]}
assert r["summary"] == {"pass": 1, "provisional": 0, "rejected": 1, "total": 2}, r["summary"]
assert v["1"]["bucket"] == "REJECTED" and v["1"]["first_blocking_check"] == "dimensions", v["1"]["first_blocking_check"]
assert v["2"]["bucket"] == "PASS", v["2"]["bucket"]
assert r["rejections_by_check"] == {"dimensions": 1}, r["rejections_by_check"]
PY
# Negative: a grid where every variant breaks the bbox exits 3 with no PASS.
printf '{"params": {"wall": [1, 3]}, "max_variants": 4}\n' > "$tmp/grid.json"
out=$("$BIN" variants --project "$P" --grid "$tmp/grid.json" 2>&1); rc=$?
[ "$rc" = 3 ] || die "no variant passes: expected exit 3, got $rc"
# Oversize grid is a usage error naming the count.
printf '{"params": {"wall": [1, 2, 3]}, "max_variants": 2}\n' > "$tmp/grid.json"
out=$("$BIN" variants --project "$P" --grid "$tmp/grid.json" 2>&1); rc=$?
[ "$rc" = 4 ] && grep -q "3 variants" <<< "$out" || die "oversize grid: expected exit 4 naming 3 variants, got $rc"
exit 0
