#!/usr/bin/env bash
set -euo pipefail

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cli="$SCAD_MODELER_SCRIPTS/incidents.py"
entry='{"id":"INC-2026-11-02-01","date":"2026-11-02","title":"Fit","where":"fixture","symptom":"gap","root_cause":"bearing","fix":"replace","promoted_to_rule":"not yet"}'
printf '{"schema_version":1,"entries":[%s]}\n' "$entry" > "$scratch/valid.json"
printf '{"schema_version":1,"entries":[%s]}\n' "${entry/INC-2026-11-02-01/BAD-ID}" > "$scratch/invalid.json"
printf '{"schema_version":1,"entries":[%s,%s]}\n' "$entry" "$entry" > "$scratch/duplicate.json"
python3 "$cli" check --file "$scratch/valid.json"
for invalid in invalid duplicate; do
    if python3 "$cli" check --file "$scratch/$invalid.json"; then
        echo "check passed on $invalid incidents" >&2
        exit 1
    fi
done
