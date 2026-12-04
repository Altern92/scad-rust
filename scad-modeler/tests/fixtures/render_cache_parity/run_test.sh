#!/usr/bin/env bash
# Render cache: a warm run must print the same CHECK_RESULT lines as a cold run
# (SCAD_NO_CACHE=1), and editing a file reached only through include<> must not
# return the stale render.
set -uo pipefail
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
P="$t/p"; mkdir -p "$P/parts"
printf 'W = 20;\n' > "$P/parts/dims.scad"
printf '// EXPECTED_BBOX: [20, 10, 5]\ninclude <dims.scad>\ncube([W, 10, 5]);\n' > "$P/parts/plate.scad"
res() { (cd "$P" && "$SCAD_CHECK_BIN" validate --all 2>&1) | grep '^CHECK_RESULT' | sort; }
cold=$(SCAD_NO_CACHE=1 res); [ -n "$cold" ] || die "cold run printed no CHECK_RESULT"
res >/dev/null
warm=$(res)
[ "$cold" = "$warm" ] || { out="cold:
$cold
warm:
$warm"; die "warm cache changed CHECK_RESULT lines"; }
grep -q 'dimensions=PASS' <<< "$warm" || { out=$warm; die "baseline dimensions not PASS"; }
printf 'W = 30;\n' > "$P/parts/dims.scad"
out=$(res)
grep -q 'dimensions=FAIL' <<< "$out" || die "edited include<> file served a stale render"
echo "render_cache_parity: cold == warm, include edit invalidates"
