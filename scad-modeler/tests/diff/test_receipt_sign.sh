#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
export SCAD_RECEIPT_KEY="$scratch/key"
python=$(bash "$root/scripts/resolve_python.sh" --print)

"$python" - "$scratch" <<'PY'
import json
from pathlib import Path
import sys

root = Path(sys.argv[1])
state = {
    "verdict": "PASS",
    "z": {"日本語": "🍃", "a": "\n\t\x7f"},
    "A": [1e-5, 1e-4, 1e15, 1e16, -0.0, 5e-324, 1e308, 10**80],
    "status": {"coverage": 1.0, "flags": [False, None]},
}
for name in ["py", "rust", *map(str, range(8))]:
    (root / f"{name}.json").write_text(json.dumps(state), encoding="utf-8")
PY

pids=()
for index in {0..7}; do
    SCAD_ENGINE=rust "$python" "$root/scripts/receipt_sign.py" sign "$scratch/$index.json" &
    pids+=("$!")
done
for pid in "${pids[@]}"; do wait "$pid"; done

SCAD_ENGINE=py "$python" "$root/scripts/receipt_sign.py" sign "$scratch/py.json"
SCAD_ENGINE=rust "$python" "$root/scripts/receipt_sign.py" sign "$scratch/rust.json"

cmp "$scratch/py.json" "$scratch/rust.json"
for index in {0..7}; do cmp "$scratch/py.json" "$scratch/$index.json"; done
SCAD_ENGINE=rust "$python" "$root/scripts/receipt_sign.py" verify "$scratch/py.json"
SCAD_ENGINE=py "$python" "$root/scripts/receipt_sign.py" verify "$scratch/rust.json"

"$python" - "$scratch" <<'PY'
import json
from pathlib import Path
import stat
import sys

root = Path(sys.argv[1])
key = root / "key"
assert stat.S_IMODE(key.stat().st_mode) == 0o600
state = json.loads((root / "rust.json").read_text())
modified = dict(state, status={"coverage": 2})
unsigned = {k: v for k, v in state.items() if k != "hmac"}
for name, data in [("modified", modified), ("unsigned", unsigned)]:
    (root / f"{name}.json").write_text(json.dumps(data), encoding="utf-8")
(root / "other_key").write_bytes(b"other temporary key for differential test")
PY

for engine in rust py; do
    for name in modified unsigned; do
        if SCAD_ENGINE="$engine" "$python" "$root/scripts/receipt_sign.py" verify "$scratch/$name.json"; then
            echo "$engine accepted $name" >&2
            exit 1
        fi
    done
    if SCAD_ENGINE="$engine" SCAD_RECEIPT_KEY="$scratch/other_key" "$python" "$root/scripts/receipt_sign.py" verify "$scratch/rust.json"; then
        echo "$engine accepted a different HMAC key" >&2
        exit 1
    fi
done
echo 'Both engines produced identical signed JSON and rejected modified, unsigned, and foreign-key receipts.'
