#!/usr/bin/env bash
# INCIDENTS.json stores structured incident entries queried via scripts/scad-check incidents.
# Verify:
#   1. INCIDENTS.json passes schema validation (check)
#   2. list / search / show / add work deterministically
#   3. check rejects a corrupted entry (negative test)
set -uo pipefail

INC="$SCAD_MODELER_SCRIPTS/../../INCIDENTS.json"
CLI="$SCAD_CHECK_BIN"

[ -f "$INC" ] || { echo "no INCIDENTS.json at $INC" >&2; exit 1; }
[ -x "$CLI" ] || { echo "no scad-check executable at $CLI" >&2; exit 1; }

# --- 1. schema check passes on real INCIDENTS.json --------------------------
"$CLI" incidents check --file "$INC" || exit 1

# --- 2. list / search / show / add on a scratch copy ------------------------
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cp "$INC" "$scratch/inc.json"

# capture first: grep -q closing the pipe early made list die with BrokenPipe under pipefail (flaky under load)
out=$("$CLI" incidents list --file "$scratch/inc.json"); grep -q "^INC-2026-11-02-01" <<< "$out" || {
    echo "list did not return INC-2026-11-02-01" >&2; exit 1
}
out=$("$CLI" incidents search "INC-2026-11-02-01" --file "$scratch/inc.json"); grep -q "INC-2026-11-02-01" <<< "$out" || {
    echo "search did not find the requested incident id" >&2; exit 1
}
out=$("$CLI" incidents show "INC-2026-11-02-01" --file "$scratch/inc.json"); grep -q '"date": "2026-11-02"' <<< "$out" || {
    echo "show did not return JSON for INC-2026-11-02-01" >&2; exit 1
}
"$CLI" incidents add \
    --file "$scratch/inc.json" \
    --date "2026-11-02" \
    --title "synthetic test incident" \
    --where "tests/fixtures/incidents_index_accurate" \
    --symptom "none" \
    --root-cause "test" \
    --fix "none" >/dev/null || { echo "add failed" >&2; exit 1; }
"$CLI" incidents check --file "$scratch/inc.json" >/dev/null || {
    echo "check failed after add" >&2; exit 1
}

# --- 3. corrupted entry must fail check -------------------------------------
awk '!changed && /"id":/ { sub(/"id": "[^"]*"/, "\"id\": \"BAD-ID\""); changed=1 } { print }' \
    "$scratch/inc.json" > "$scratch/invalid.json"
mv "$scratch/invalid.json" "$scratch/inc.json"
if "$CLI" incidents check --file "$scratch/inc.json" >/dev/null 2>&1; then
    echo "check passed on invalid incident ID" >&2
    exit 1
fi

echo "ok  INCIDENTS.json validated (check + list + search + show + add + negative check)"
exit 0
