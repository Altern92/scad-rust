#!/usr/bin/env bash
# Compatibility entry point for callers that still use the former script name.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
binary=${SCAD_CHECK_BIN:-"$here/bin/scad-check"}
if [[ ! -x "$binary" && -x "$binary.exe" ]]; then binary="$binary.exe"; fi
if [[ ! -x "$binary" ]]; then
    printf 'ERROR: scad-check executable not found: %s\n' "$binary" >&2
    exit 5
fi
exec "$binary" validate "$@"
