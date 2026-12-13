#!/usr/bin/env bash
# Editing a declared size expectation must invalidate a cached verdict and match a cold run.
set -uo pipefail
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
P="$t/p"; mkdir -p "$P/parts"
cat > "$P/parts/plate.scad" <<'SCAD'
// EXPECTED_BBOX: [20, 10, 5]
// EXPECTED_THROUGH_HOLES: 0
cube([20, 10, 5]);
SCAD
run() { (cd "$P" && "$SCAD_CHECK_BIN" validate --all 2>&1); }
out=$(run); grep -q 'dimensions=PASS' <<< "$out" || die "baseline dimensions not PASS"
out=$(run); grep -q '^VERDICT CACHED: check_dimensions' <<< "$out" || die "baseline warm dimensions did not use cached verdict"
sed 's/EXPECTED_BBOX: \[20, 10, 5\]/EXPECTED_BBOX: [30, 10, 5]/' "$P/parts/plate.scad" > "$t/plate.scad"
mv "$t/plate.scad" "$P/parts/plate.scad"
warm=$(run)
grep -q 'dimensions=FAIL' <<< "$warm" || die "edited declaration did not fail dimensions"
grep -q '^VERDICT CACHED: check_dimensions' <<< "$warm" && die "edited declaration reused stale verdict"
# Every check that reads the edited file recomputes: no cached verdict and no cached render at all.
grep -q '^VERDICT CACHED' <<< "$warm" && die "edited declaration reused a cached verdict"
grep -Eq '^checks: 0 of [1-9][0-9]* verdicts reused' <<< "$warm" || die "edited declaration did not recompute every cached check"
grep -q '^render: 0 of 1 renders reused' <<< "$warm" || die "edited declaration reused the cached render"
rm -rf "$P/build"
cold=$(run)
grep -q 'dimensions=FAIL' <<< "$cold" || die "cold changed project did not fail dimensions"
printf '%s\n' "$warm" | grep '^CHECK_RESULT ' > "$t/warm.verdicts"
printf '%s\n' "$cold" | grep '^CHECK_RESULT ' > "$t/cold.verdicts"
cmp -s "$t/warm.verdicts" "$t/cold.verdicts" || die "warm changed-project verdicts differ from cold"
echo "cache_attack_declaration: edited declaration invalidates cached verdict and matches cold"
