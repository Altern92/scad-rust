#!/usr/bin/env bash
set -euo pipefail

skill=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
python=$(bash "$skill/scripts/resolve_python.sh" --print)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

export SCAD_ENGINE_DIFF_LOG="$work/engine_diff.jsonl"
cat > plan.md <<'MD'
## Options
| Option | Description |
|--|--|
| A | First |
| B | Second |
MD
set +e
SCAD_ENGINE=py "$python" "$skill/scripts/check_plan.py" --plan plan.md > py.out 2> py.err
py_exit=$?
SCAD_ENGINE=diff "$python" "$skill/scripts/check_plan.py" --plan plan.md > diff.out 2> diff.err
diff_exit=$?
set -e
test "$py_exit" -eq 1
test "$diff_exit" -eq "$py_exit"
cmp py.out diff.out
cmp py.err diff.err

printf '#!/usr/bin/env bash\nprintf "alternate shadow output\\n"\nexit 0\n' > shadow-stub
chmod +x shadow-stub
set +e
SCAD_ENGINE=diff SCAD_CHECK_BIN="$work/shadow-stub" "$python" "$skill/scripts/check_plan.py" --plan plan.md > diff.out 2> diff.err
diff_exit=$?
set -e
test "$diff_exit" -eq "$py_exit"
cmp py.out diff.out
cmp py.err diff.err

"$python" - "$SCAD_ENGINE_DIFF_LOG" <<'PY'
import json
import sys
from pathlib import Path

same, different = map(json.loads, Path(sys.argv[1]).read_text(encoding="utf-8").splitlines())
assert same["checker"] == different["checker"] == "check_plan"
assert same["match"] is True and same["python_exit"] == same["rust_exit"] == 1
assert different["match"] is False and different["python_exit"] == 1 and different["rust_exit"] == 0
assert different["rust_stdout"] == "alternate shadow output\n"
print("Shadow self-test: exact match and deliberate mismatch recorded; Python verdict delivered.")
PY
