#!/usr/bin/env bash
# GitHub Actions wrapper: the snapshot AppImage is extracted to avoid FUSE.
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)"
APP="$ROOT/squashfs-root/AppRun"
[ -x "$APP" ] || { echo "OpenSCAD snapshot is not extracted: $APP" >&2; exit 127; }
exec "$APP" "$@"
