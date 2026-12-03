#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MODEL_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
RUST_DIR="$MODEL_DIR/rust"
RUST_TARGET_DIR="${CARGO_TARGET_DIR:-$RUST_DIR/target}"

cargo build --manifest-path "$RUST_DIR/Cargo.toml" --target-dir "$RUST_TARGET_DIR" --release --locked --offline
name=scad-check
if [[ -f "$RUST_TARGET_DIR/release/scad-check.exe" ]]; then name=scad-check.exe; fi
mkdir -p "$MODEL_DIR/bin"
staged="$(mktemp "$MODEL_DIR/bin/.$name.XXXXXX")"
trap 'rm -f -- "$staged"' EXIT
cp "$RUST_TARGET_DIR/release/$name" "$staged"
chmod 755 "$staged"
mv -f -- "$staged" "$MODEL_DIR/bin/$name"
