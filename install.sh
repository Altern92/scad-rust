#!/usr/bin/env bash
# Install the three skills with a user-supplied native scad-check executable.
# No network access, build, global PATH modification, or tests are performed.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: install.sh --bin PATH [--target DIR] [--replace]

--bin PATH    Release scad-check executable (named scad-check)
--target DIR  Skill root (default: ~/.claude/skills)
--replace     Replace existing skill directories after staging a complete package
--sha256 HEX  Require this binary SHA-256 before executing it
EOF
}

BIN=""
TARGET="${HOME}/.claude/skills"
REPLACE=0
SHA256=""
while (($#)); do
  case "$1" in
    --bin) (($# >= 2)) || { usage >&2; exit 2; }; BIN="$2"; shift 2 ;;
    --target) (($# >= 2)) || { usage >&2; exit 2; }; TARGET="$2"; shift 2 ;;
    --replace) REPLACE=1; shift ;;
    --sha256) (($# >= 2)) || { usage >&2; exit 2; }; SHA256="$2"; [ -n "$SHA256" ] || { echo "ERROR: --sha256 requires a nonempty hash" >&2; exit 2; }; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "ERROR: unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done
[ -n "$BIN" ] || { echo "ERROR: --bin is required" >&2; exit 2; }
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
[ -x "$BIN" ] || { echo "ERROR: binary is not executable: $BIN" >&2; exit 1; }
if [ -n "$SHA256" ]; then
  if command -v sha256sum >/dev/null 2>&1; then ACTUAL="$(sha256sum "$BIN" | awk '{print $1}')";
  elif command -v shasum >/dev/null 2>&1; then ACTUAL="$(shasum -a 256 "$BIN" | awk '{print $1}')";
  else echo "ERROR: sha256sum or shasum is required for --sha256" >&2; exit 1; fi
  [[ "$ACTUAL" == "$SHA256" ]] || { echo "ERROR: binary SHA-256 mismatch" >&2; exit 1; }
fi
VERSION="$("$BIN" --version 2>/dev/null)" || { echo "ERROR: binary failed --version" >&2; exit 1; }
EXPECTED="scad-check 2.0.0"
[[ "$VERSION" == "$EXPECTED" ]] || { echo "ERROR: expected $EXPECTED, got: $VERSION" >&2; exit 1; }

SKILLS=(openscad-cad scad-modeler openscad-organic)
for name in "${SKILLS[@]}"; do
  [ -f "$ROOT/$name/SKILL.md" ] || { echo "ERROR: missing $name/SKILL.md" >&2; exit 1; }
done
mkdir -p "$TARGET"
TARGET="$(cd -- "$TARGET" && pwd -P)"
for name in "${SKILLS[@]}"; do
  if { [ -e "$TARGET/$name" ] || [ -L "$TARGET/$name" ]; } && [ "$REPLACE" -ne 1 ]; then
    echo "ERROR: $TARGET/$name already exists; choose another --target or pass --replace" >&2
    exit 1
  fi
done
if [ -e "$TARGET/INCIDENTS.json" ] && [ ! -f "$TARGET/INCIDENTS.json" ]; then
  echo "ERROR: shared INCIDENTS.json destination exists and is not a regular file" >&2
  exit 1
fi
if [ -e "$TARGET/references" ] && [ ! -d "$TARGET/references" ]; then
  echo "ERROR: shared references destination exists and is not a directory" >&2
  exit 1
fi
if [ -e "$TARGET/references/retrieval.md" ] && [ ! -f "$TARGET/references/retrieval.md" ]; then
  echo "ERROR: shared retrieval.md destination exists and is not a regular file" >&2
  exit 1
fi

STAGE="$(mktemp -d "$TARGET/.scad-rust-install.XXXXXXXX")"
cleanup() { rm -rf -- "$STAGE"; }
trap cleanup EXIT
FROM_GIT=0
# Inside this repo's own checkout install only tracked files (untracked scratch never ships);
# an unpacked release archive has no .git and is copied whole.
[ "$(git -C "$ROOT" rev-parse --show-toplevel 2>/dev/null)" = "$ROOT" ] && FROM_GIT=1
for name in "${SKILLS[@]}"; do
  mkdir -p "$STAGE/$name"
  if [ "$FROM_GIT" -eq 1 ]; then
    git -C "$ROOT/$name" ls-files -z --cached -- . ':(exclude)rust' ':(exclude)target' ':(exclude)bin' |
      tar --null -cf - -C "$ROOT/$name" -T - | tar -xf - -C "$STAGE/$name"
  else
    tar --exclude='./.git' \
        --exclude='./rust' --exclude='./target' --exclude='./bin' \
        -cf - -C "$ROOT/$name" . | tar -xf - -C "$STAGE/$name"
  fi
done
mkdir -p "$STAGE/scad-modeler/bin"
case "$(basename -- "$BIN")" in
  scad-check) install -m 755 "$BIN" "$STAGE/scad-modeler/bin/scad-check" ;;
  *) echo "ERROR: binary basename must be scad-check" >&2; exit 1 ;;
esac
mkdir -p "$STAGE/references"
if [ -f "$ROOT/references/retrieval.md" ]; then cp "$ROOT/references/retrieval.md" "$STAGE/references/retrieval.md"; fi
cp "$ROOT/INCIDENTS.json" "$STAGE/INCIDENTS.json"
mkdir -p "$STAGE/backup"
installed=()
backed_up=()
rollback() {
  local restore_failed=0 name
  for ((i=${#installed[@]}-1; i>=0; i--)); do
    name="${installed[$i]}"
    rm -rf -- "$TARGET/$name" || restore_failed=1
  done
  for ((i=${#backed_up[@]}-1; i>=0; i--)); do
    name="${backed_up[$i]}"
    mv -- "$STAGE/backup/$name" "$TARGET/$name" || restore_failed=1
  done
  return "$restore_failed"
}
on_error() {
  local status=$?
  trap - ERR
  if rollback; then
    rm -rf -- "$STAGE"
  else
    trap - EXIT
    echo "ERROR: rollback incomplete; original files remain staged at $STAGE/backup" >&2
  fi
  exit "$status"
}
trap on_error ERR
for name in "${SKILLS[@]}"; do
  if [ -e "$TARGET/$name" ] || [ -L "$TARGET/$name" ]; then
    mv -- "$TARGET/$name" "$STAGE/backup/$name"
    backed_up+=("$name")
  fi
done
for name in "${SKILLS[@]}"; do
  mv -- "$STAGE/$name" "$TARGET/$name"
  installed+=("$name")
done
trap - ERR
# Shared context is additive: never replace an existing user's incident log or
# retrieval guide. They are part of the installed skill contract when absent.
if [ ! -e "$TARGET/INCIDENTS.json" ]; then cp "$STAGE/INCIDENTS.json" "$TARGET/INCIDENTS.json"; fi
if [ -f "$STAGE/references/retrieval.md" ] && [ ! -e "$TARGET/references/retrieval.md" ]; then
  mkdir -p "$TARGET/references"
  cp "$STAGE/references/retrieval.md" "$TARGET/references/retrieval.md"
fi
echo "Installed $VERSION skills into $TARGET"
