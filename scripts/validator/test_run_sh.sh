#!/usr/bin/env bash
set -euo pipefail
HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
TMP="$(mktemp -d)"
trap 'rm -rf -- "$TMP"' EXIT
mkdir -p "$TMP/project with spaces" "$TMP/out"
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

# Record each invocation separately and emulate the validation-produced file.
cat > "$TMP/docker" <<'DOCKER'
#!/usr/bin/env bash
set -eu
printf '%s\n' "$*" >> "$DOCKER_LOG"
count=$(wc -l < "$DOCKER_LOG" | tr -d ' ')
if [[ "$count" == 1 ]]; then
  private=$(printf '%s\n' "$*" | sed -n 's/.*src=\([^,]*\),dst=\/private.*/\1/p')
  case "${FAKE_STATE:-regular}" in
    regular) printf '{"mode":"--all"}\n' > "$private/.validation_state.json" ;;
    symlink) ln -s "$private/target" "$private/.validation_state.json" ;;
  esac
  printf '{"ok":true}\n' > "$private/result.json"
fi
DOCKER
chmod +x "$TMP/docker"
REAL="$(cd -- "$TMP" && pwd -P)"
: > "$TMP/docker.log"
DOCKER="$TMP/docker" DOCKER_LOG="$TMP/docker.log" TEST_OUT="$TMP/out" \
  "$HERE/run.sh" "$TMP/project with spaces" --key "$TMP/key" --out "$TMP/out"
FIRST="$(sed -n '1p' "$TMP/docker.log")"
SECOND="$(sed -n '2p' "$TMP/docker.log")"
has_required_flags $FIRST || fail "validation container isolation flags missing"
[[ "$FIRST" == *"src=$REAL/project with spaces,dst=/in,readonly"* ]] || fail "project not mounted read-only with its spaced path"
[[ "$FIRST" != *"receipt.key"* ]] || fail "real key was mounted into the validation container"
[[ "$FIRST" == *"SCAD_RECEIPT_KEY=/scratch/throwaway.key"* ]] || fail "validation did not use its throwaway key"
[[ "$FIRST" == *"/scratch/project/build"* && "$FIRST" != *"ln -s"* ]] || fail "build directory is not created as a real directory"
[[ "$FIRST" == *"dst=/private"* && "$FIRST" != *"dst=/out"* ]] || fail "validation output was not staged privately"
[[ "$SECOND" == *"src=$REAL/key,dst=/run/secrets/receipt.key,readonly"* ]] || fail "signing step did not receive read-only key"
[[ "$SECOND" == *"receipt-sign sign /private/.validation_state.json"* ]] || fail "second step did not sign only private validation state"
[[ "$SECOND" == *"dst=/private"* && "$SECOND" != *"dst=/out"* ]] || fail "signing step did not use private staging"
[[ "$SECOND" != *"xvfb-run"* && "$SECOND" != *"/in"* ]] || fail "signing step can run project code"
[[ "$FIRST" == *"--tmpfs /scratch:rw"* ]] || fail "no /scratch tmpfs"
[[ -f "$TMP/out/result.json" && -f "$TMP/out/.validation_state.json" ]] || fail "private outputs were not moved to host output after signing"

chmod 600 "$TMP/key"
if DOCKER=echo "$HERE/run.sh" "$TMP/project with spaces" --key "$TMP/key" --out "$TMP/out" >/dev/null 2>&1; then
  fail "a key readable beyond 0400 was accepted"
fi
chmod 400 "$TMP/key"

mkdir -p "$TMP/copy-src" "$TMP/copy-dst" "$TMP/outside"
: > "$TMP/outside/secret"
ln -s "$TMP/outside/secret" "$TMP/copy-src/plan.md"
if "$HERE/copy_project.sh" "$TMP/copy-src" "$TMP/copy-dst" >/dev/null 2>&1; then
  fail "copy step accepted a project symlink to an outside file"
fi
rm "$TMP/copy-src/plan.md"
ln "$TMP/outside/secret" "$TMP/copy-src/hardlinked.txt"
if "$HERE/copy_project.sh" "$TMP/copy-src" "$TMP/copy-dst" >/dev/null 2>&1; then
  fail "copy step accepted a hard-linked project file"
fi
rm "$TMP/copy-src/hardlinked.txt"
mkdir -p "$TMP/copy-src/build"
printf '{"mode":"--all","forged":true}\n' > "$TMP/copy-src/build/.validation_state.json"
"$HERE/copy_project.sh" "$TMP/copy-src" "$TMP/copy-dst"
[[ -d "$TMP/copy-dst/build" ]] || fail "copy step did not create an isolated build directory"
[[ ! -e "$TMP/copy-dst/build/.validation_state.json" ]] || fail "copy step retained a project-supplied validation record"

: > "$TMP/docker.log"
if DOCKER="$TMP/docker" DOCKER_LOG="$TMP/docker.log" TEST_OUT="$TMP/out" FAKE_STATE=symlink \
  "$HERE/run.sh" "$TMP/project with spaces" --key "$TMP/key" --out "$TMP/out" >/dev/null 2>&1; then
  fail "a symlinked output validation state was silently accepted"
fi

# A run that fails (exit 3) is not signed and its exit code is passed on.
cat > "$TMP/docker-fail" <<'DOCKER'
#!/usr/bin/env bash
set -eu
printf '%s\n' "$*" >> "$DOCKER_LOG"
private=$(printf '%s\n' "$*" | sed -n 's/.*src=\([^,]*\),dst=\/private.*/\1/p')
printf '{"mode":"--all"}\n' > "$private/.validation_state.json"
exit 3
DOCKER
chmod +x "$TMP/docker-fail"
: > "$TMP/docker.log"
set +e
DOCKER="$TMP/docker-fail" DOCKER_LOG="$TMP/docker.log" \
  "$HERE/run.sh" "$TMP/project with spaces" --key "$TMP/key" --out "$TMP/out" >/dev/null 2>&1
FAIL_RC=$?
set -e
[[ "$FAIL_RC" == 3 ]] || fail "failed run did not exit 3 (got $FAIL_RC)"
[[ "$(wc -l < "$TMP/docker.log" | tr -d ' ')" == 1 ]] || fail "a failed run was followed by a signing call"
! grep -q 'receipt-sign' "$TMP/docker.log" || fail "a failed run was signed"
echo "validator run.sh isolation flags passed"
