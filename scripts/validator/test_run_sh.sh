#!/usr/bin/env bash
set -euo pipefail
HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
ROOT="$(cd -- "$HERE/../.." && pwd -P)"
TMP="$(mktemp -d)"
trap 'rm -rf -- "$TMP"' EXIT
mkdir -p "$TMP/project with spaces" "$TMP/out"
: > "$TMP/out/.validation_state.json"
: > "$TMP/key"
chmod 400 "$TMP/key"

CHECK_FLAGS=(--network none --read-only --cap-drop ALL --security-opt no-new-privileges --pids-limit 256 --memory 4g --cpus 2)
has_required_flags() {
  local joined=" $* " flag
  for flag in "${CHECK_FLAGS[@]}"; do [[ "$joined" == *" $flag "* ]] || return 1; done
}
has_required_flags "${CHECK_FLAGS[@]}"
if has_required_flags --read-only --cap-drop ALL --security-opt no-new-privileges --pids-limit 256 --memory 4g --cpus 2; then
  echo "missing --network none was not rejected" >&2; exit 1
fi

fail() { echo "FAIL: $*" >&2; exit 1; }
OUTPUT="$(DOCKER=echo "$HERE/run.sh" "$TMP/project with spaces" --key "$TMP/key" --out "$TMP/out")"
# Explicit `|| fail`: bash 3.2 (macOS) does not stop `set -e` on a failing [[ ]].
has_required_flags $OUTPUT || fail "isolation flag missing in: $OUTPUT"
REAL="$(cd -- "$TMP" && pwd -P)"
[[ "$OUTPUT" == *"src=$REAL/project with spaces,dst=/in,readonly"* ]] || fail "project not mounted read-only with its spaced path"
[[ "$OUTPUT" == *"src=$REAL/key,dst=/run/secrets/receipt.key,readonly"* ]] || fail "signing step did not receive read-only key"
[[ "$OUTPUT" == *"--tmpfs /scratch:rw"* ]] || fail "no /scratch tmpfs"
chmod 600 "$TMP/key"
if DOCKER=echo "$HERE/run.sh" "$TMP/project with spaces" --key "$TMP/key" --out "$TMP/out" >/dev/null 2>&1; then
  fail "a key readable beyond 0400 was accepted"
fi
mkdir -p "$TMP/copy-src" "$TMP/copy-dst" "$TMP/outside"
: > "$TMP/outside/secret"
ln -s "$TMP/outside/secret" "$TMP/copy-src/plan.md"
if "$HERE/copy_project.sh" "$TMP/copy-src" "$TMP/copy-dst" >/dev/null 2>&1; then
  fail "copy step accepted a project symlink to an outside file"
fi
echo "validator run.sh isolation flags passed"
