#!/usr/bin/env bash
# Keep the release version gate identical in the POSIX and PowerShell installers.
set -euo pipefail
root="${1:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)}"
sh_file="$root/install.sh"
ps_file="$root/install.ps1"

sh_count=$(grep -Ec '^EXPECTED="scad-check [0-9]+\.[0-9]+\.[0-9]+"$' "$sh_file" || true)
ps_count=$(grep -Ec '^\$Expected = "scad-check [0-9]+\.[0-9]+\.[0-9]+"$' "$ps_file" || true)
if [[ "$sh_count" -ne 1 || "$ps_count" -ne 1 ]]; then
    echo "FAIL: expected exactly one version line in each installer" >&2
    exit 1
fi
sh_expected=$(sed -nE 's/^EXPECTED="(scad-check [0-9]+\.[0-9]+\.[0-9]+)"$/\1/p' "$sh_file")
ps_expected=$(sed -nE 's/^\$Expected = "(scad-check [0-9]+\.[0-9]+\.[0-9]+)"$/\1/p' "$ps_file")
if [[ "$sh_expected" != "$ps_expected" ]]; then
    echo "FAIL: install.sh expects '$sh_expected', install.ps1 expects '$ps_expected'" >&2
    exit 1
fi
echo "install EXPECTED versions match: $sh_expected"
