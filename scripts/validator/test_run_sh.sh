#!/usr/bin/env bash
set -euo pipefail
HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
ROOT="$(cd -- "$HERE/../.." && pwd -P)"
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

OUTPUT="$(DOCKER=echo "$HERE/run.sh" "$TMP/project with spaces" --key "$TMP/key" --out "$TMP/out")"
for flag in "${CHECK_FLAGS[@]}"; do [[ "$OUTPUT" == *"$flag"* ]] || { echo "missing flag: $flag" >&2; exit 1; }; done
[[ "$OUTPUT" == *"$TMP/project with spaces:/in,readonly"* ]]
[[ "$OUTPUT" == *"$TMP/key:/run/secrets/receipt.key,readonly"* ]]
[[ "$OUTPUT" == *"--tmpfs /scratch:rw"* ]]
echo "validator run.sh isolation flags passed"
