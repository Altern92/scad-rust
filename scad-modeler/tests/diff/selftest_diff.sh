#!/usr/bin/env bash
set -euo pipefail
diff_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
python="$(bash "$diff_dir/../../scripts/resolve_python.sh" --print)"
"$python" "$diff_dir/test_run_diff.py"
bash "$diff_dir/run_diff.sh" check_plan --py-vs-baseline
