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
echo "test_install: tracked only, two installs identical"
