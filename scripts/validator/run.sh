#!/usr/bin/env bash
set -euo pipefail

usage() { echo "Usage: $0 <project-dir> [--key <host key file>] [--out <host directory>] [-- scad-check args]" >&2; exit 2; }
[[ $# -ge 1 ]] || usage
PROJECT="$(cd -- "$1" && pwd -P)"
shift
KEY=""
OUT="./validator-out"
ARGS=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --key) [[ $# -ge 2 ]] || usage; KEY="$(cd -- "$(dirname -- "$2")" && pwd -P)/$(basename -- "$2")"; shift 2 ;;
    --out) [[ $# -ge 2 ]] || usage; OUT="$2"; shift 2 ;;
    --) shift; ARGS=("$@"); break ;;
    *) usage ;;
  esac
done
OUT="$(mkdir -p -- "$OUT" && cd -- "$OUT" && pwd -P)"
DOCKER_BIN="${DOCKER:-docker}"
IMAGE="${VALIDATOR_IMAGE:-scad-rust-validator:local}"
PIDS="${VALIDATOR_PIDS:-256}" MEMORY="${VALIDATOR_MEMORY:-4g}" CPUS="${VALIDATOR_CPUS:-2}"
# The limit runs inside the container (coreutils timeout), so it stops the container's processes
# and not only the docker client; macOS hosts have no `timeout`.
TIMEOUT_S="${VALIDATOR_TIMEOUT:-3600}"
[[ "$TIMEOUT_S" =~ ^[1-9][0-9]*$ ]] || { echo "VALIDATOR_TIMEOUT must be a positive number of seconds" >&2; exit 4; }
RUN_UID="$(id -u)" RUN_GID="$(id -g)"
[[ "$RUN_UID" != 0 ]] || { echo "run the validator as a non-root host user" >&2; exit 2; }

if [[ -n "$KEY" ]]; then
  [[ -f "$KEY" ]] || { echo "key file not found: $KEY" >&2; exit 2; }
  KEY_MODE="$(stat -c '%a' "$KEY" 2>/dev/null || stat -f '%Lp' "$KEY")"  # GNU first: GNU 'stat -f' succeeds with filesystem info
  [[ "$KEY_MODE" == 400 ]] || { echo "key file must have mode 0400 (found $KEY_MODE)" >&2; exit 2; }
fi
CMD=(validate --all --result-json /scratch/result.json)
if [[ ${#ARGS[@]} -gt 0 ]]; then CMD=("${ARGS[@]}"); fi

# Do not let a previous run leave a record that the signing step could mistake
# for output from this validation.
rm -f -- "$OUT/.validation_state.json"
PRIVATE="$(mktemp -d)"
chmod 700 "$PRIVATE"
trap 'rm -rf -- "$PRIVATE"' EXIT

set +e
"$DOCKER_BIN" run --rm --network none --read-only --cap-drop ALL --security-opt no-new-privileges \
  --pids-limit "$PIDS" --memory "$MEMORY" --cpus "$CPUS" --user "$RUN_UID:$RUN_GID" \
  --tmpfs "/scratch:rw,noexec,nosuid,size=4g,uid=$RUN_UID,gid=$RUN_GID,mode=700" \
  --tmpfs "/tmp:rw,noexec,nosuid,size=64m,mode=1777" --env HOME=/scratch \
  --mount "type=bind,src=$PROJECT,dst=/in,readonly" --mount "type=bind,src=$PRIVATE,dst=/private" \
  --env "VALIDATOR_TIMEOUT=$TIMEOUT_S" \
  --workdir /scratch "$IMAGE" /bin/sh -c \
  'mkdir -p /scratch/project/build || exit 2; validator-copy-project /in /scratch/project || exit 2; head -c 32 /dev/urandom > /scratch/throwaway.key; chmod 600 /scratch/throwaway.key; cd /scratch/project || exit 2; SCAD_RECEIPT_KEY=/scratch/throwaway.key timeout -k 10 "$VALIDATOR_TIMEOUT" xvfb-run -a scad-check "$@"; rc=$?; cp -f /scratch/result.json /private/result.json 2>/dev/null || true; state=/scratch/project/build/.validation_state.json; if [ -e "$state" ] || [ -L "$state" ]; then cp -P "$state" /private/.validation_state.json || exit 2; fi; exit "$rc"' sh "${CMD[@]}"
RC=$?
set -e
# coreutils timeout: 124 = limit hit, 137 = had to be killed. Not a verdict: report inconclusive.
if [[ "$RC" == 124 || "$RC" == 137 ]]; then
  echo "validator run stopped after VALIDATOR_TIMEOUT=${TIMEOUT_S}s; result not signed" >&2
  RC=5
fi
# Only a run that exited 0 is signed: a failed or inconclusive run gets no signature.
if [[ -n "$KEY" && "$RC" == 0 ]]; then
  STATE="$PRIVATE/.validation_state.json"
  if [[ -L "$STATE" || ( -e "$STATE" && ! -f "$STATE" ) ]]; then
    echo "validation state must be a regular file, not a symlink" >&2
    exit 2
  fi
  if [[ -f "$STATE" ]]; then
    "$DOCKER_BIN" run --rm --network none --read-only --cap-drop ALL --security-opt no-new-privileges \
    --user "$RUN_UID:$RUN_GID" --mount "type=bind,src=$PRIVATE,dst=/private" \
    --mount "type=bind,src=$KEY,dst=/run/secrets/receipt.key,readonly" "$IMAGE" /bin/sh -c \
      'test -f /private/.validation_state.json && test ! -L /private/.validation_state.json && SCAD_RECEIPT_KEY=/run/secrets/receipt.key scad-check receipt-sign sign /private/.validation_state.json' || exit 2
  fi
fi
[[ -f "$PRIVATE/result.json" ]] && mv -f -- "$PRIVATE/result.json" "$OUT/result.json"
[[ -f "$PRIVATE/.validation_state.json" ]] && mv -f -- "$PRIVATE/.validation_state.json" "$OUT/.validation_state.json"
exit "$RC"
