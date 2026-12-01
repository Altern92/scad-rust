#!/usr/bin/env bash
# Verify the release oracle from a local Git repository containing its pinned commit.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repository="$(cd "${1:?usage: verify.sh <oracle Git repository>}" && pwd)"
commit="$(cat "$here/commit.txt")"
[[ "$(git -C "$repository" rev-parse "${commit}^{commit}")" == "$commit" ]]
actual="$(git -C "$repository" archive --format=tar "$commit" | shasum -a 256)"
[[ "${actual%% *}" == "$(cat "$here/archive.sha256")" ]]

while IFS=$'\t' read -r category expected path; do
    [[ "$category" == category ]] && continue
    actual="$(git -C "$repository" show "$commit:$path" | shasum -a 256)"
    if [[ "${actual%% *}" != "$expected" ]]; then
        printf 'SHA-256 mismatch: %s\n' "$path" >&2
        exit 1
    fi
done <"$here/source.tsv"

(cd "$here" && shasum -a 256 -c oracle_env.sha256)
"${SCAD_PYTHON:-python3}" - "$here/oracle_env.txt" <<'PY'
from importlib.metadata import version
from pathlib import Path
import os
import subprocess
import sys

actual = {
    "python": subprocess.check_output([sys.executable, "--version"], text=True).strip(),
    "openscad": subprocess.check_output(
        [os.environ.get("OPENSCAD", "openscad"), "--version"], stderr=subprocess.STDOUT, text=True
    ).strip(),
}
for line in Path(sys.argv[1]).read_text().splitlines():
    name, separator, expected = line.partition("==")
    if separator:
        found = version(name)
    else:
        name, _, expected = line.partition(" ")
        found = actual[name]
    if found != expected:
        sys.exit(f"{name}: got {found!r}, expected {expected!r}")
PY
printf 'Verified oracle %s (%s source entries)\n' "$commit" "$(awk 'END{print NR-1}' "$here/source.tsv")"
