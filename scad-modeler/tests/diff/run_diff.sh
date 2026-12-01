#!/usr/bin/env bash
# Developer test tool. The checker binary itself is invoked directly.
set -euo pipefail
diff_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
scripts_dir="$diff_dir/../../scripts"
oracle_python="$(bash "$scripts_dir/resolve_python.sh" --print)"
exec "$oracle_python" "$diff_dir/run_diff.py" "$@"
