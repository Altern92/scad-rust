#!/usr/bin/env bash
set -euo pipefail
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
export SCAD_MODELER_LOG_DIR="$scratch"
python3 "$SCAD_MODELER_SCRIPTS/validation_log.py"     --checker dimensions --exit 3 --command 'validate_scad.sh'     --project 'fixture' --summary 'measurement failed'
test -s "$scratch/validation_log.jsonl"
python3 - "$scratch/validation_log.jsonl" <<'PY'
from pathlib import Path
import json
import sys

[record] = Path(sys.argv[1]).read_text().splitlines()
entry = json.loads(record)
assert entry["checker"] == "dimensions" and entry["exit_code"] == 3
assert entry["summary"] == "measurement failed"
PY
