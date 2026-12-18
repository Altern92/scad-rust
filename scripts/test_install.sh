#!/usr/bin/env bash
# P74: install.sh run from the git checkout installs tracked files only (an untracked file in a
# skill dir must not ship), and two installs give identical file lists and hashes.
# Installs only into a temp --target; never the default ~/.claude/skills.
set -uo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)"
BIN=${SCAD_CHECK_BIN:?set SCAD_CHECK_BIN to a release scad-check}
t=$(mktemp -d); probe="$ROOT/scad-modeler/untracked-install-probe-$$.txt"
trap 'rm -rf "$t" "$probe"' EXIT
die() { echo "FAIL: $1" >&2; exit 1; }
echo scratch > "$probe"
git -C "$ROOT" ls-files --error-unmatch "$probe" >/dev/null 2>&1 && die "probe is tracked"
for d in a b; do bash "$ROOT/install.sh" --bin "$BIN" --target "$t/$d" >/dev/null || die "install into $d failed"; done
[ -f "$t/a/scad-modeler/SKILL.md" ] || die "tracked SKILL.md not installed"
[ -e "$t/a/scad-modeler/$(basename "$probe")" ] && die "untracked file was installed"
sums() { (cd "$1" && find . -type f | LC_ALL=C sort | while IFS= read -r f; do shasum -a 256 "$f"; done); }
[ "$(sums "$t/a")" = "$(sums "$t/b")" ] || die "two installs differ"
cat > "$t/scad-check" <<'EOF'
#!/bin/sh
echo ran >> "$MARKER"
echo 'scad-check 2.0.0'
EOF
chmod +x "$t/scad-check"
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | awk '{print $1}'; else shasum -a 256 "$1" | awk '{print $1}'; fi; }
MARKER="$t/marker" bash "$ROOT/install.sh" --bin "$t/scad-check" --target "$t/hash-match" --sha256 "$(sha "$t/scad-check")" >/dev/null || die "matching hash rejected"
rm -f "$t/marker"
MARKER="$t/marker" bash "$ROOT/install.sh" --bin "$t/scad-check" --target "$t/hash-mismatch" --sha256 deadbeef >/dev/null 2>&1 && die "mismatching hash accepted"
[ ! -e "$t/marker" ] || die "binary ran before hash mismatch rejection"
if MARKER="$t/marker" bash "$ROOT/install.sh" --bin "$t/scad-check" --target "$t/hash-empty" --sha256 "" >/dev/null 2>&1; then die "empty hash accepted"; fi
[ ! -e "$t/marker" ] || die "binary ran after empty hash rejection"
mkdir -p "$t/no-hash-path"
ln -s "$(command -v dirname)" "$t/no-hash-path/dirname"
if PATH="$t/no-hash-path" MARKER="$t/marker" /bin/bash "$ROOT/install.sh" --bin "$t/scad-check" --target "$t/hash-no-tool" --sha256 deadbeef >"$t/no-hash.out" 2>"$t/no-hash.err"; then die "missing hash tools accepted"; fi
grep -Fq 'ERROR: sha256sum or shasum is required for --sha256' "$t/no-hash.err" || die "missing hash tools did not report the expected error"
[ ! -e "$t/marker" ] || die "binary ran after missing hash tool rejection"
echo "test_install: tracked only, reproducible copies, SHA-256 gate"
