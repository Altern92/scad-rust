#!/usr/bin/env bash
# Prepare the native Rust validation toolchain and report external CAD tools.
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
"$SCRIPT_DIR/setup_rust.sh"
BIN="$SCRIPT_DIR/../bin/scad-check"
if [[ ! -x "$BIN" && -x "$BIN.exe" ]]; then BIN="$BIN.exe"; fi
if command -v openscad >/dev/null 2>&1 || [[ -n "${OPENSCAD:-}" && -x "$OPENSCAD" ]]; then
  echo "OpenSCAD: available"
else
  echo "OpenSCAD: missing (install OpenSCAD before rendering)"
fi
if [[ -n "${OPENSCADPATH:-}" ]]; then
  echo "OpenSCAD library path: $OPENSCADPATH"
else
  echo "OpenSCAD library path: use the platform default or set OPENSCADPATH for BOSL2"
fi
if command -v gmsh >/dev/null 2>&1; then echo "Gmsh: available"; else echo "Gmsh: missing (optional)"; fi
"$BIN" doctor || status=$?
if [[ "${status:-0}" -eq 2 ]]; then exit 0; else exit "${status:-0}"; fi
