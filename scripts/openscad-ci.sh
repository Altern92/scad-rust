#!/usr/bin/env bash
# GitHub Actions wrapper: the snapshot AppImage is extracted to avoid FUSE.
set -euo pipefail
SELF="$(readlink -f -- "${BASH_SOURCE[0]}")"  # run_all.sh calls this through a symlink in a temp dir
ROOT="$(cd -- "$(dirname -- "$SELF")/.." && pwd -P)"
APP="$ROOT/squashfs-root/AppRun"
[ -x "$APP" ] || { echo "OpenSCAD snapshot is not extracted: $APP" >&2; exit 127; }
exec "$APP" "$@"
