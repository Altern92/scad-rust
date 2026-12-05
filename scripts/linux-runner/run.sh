#!/usr/bin/env bash
# Run a command on a clean checkout of a git ref inside the Linux runner container on a remote Docker host.
#   scripts/linux-runner/run.sh [--allow-p340] [--cpus N] [--memory SIZE] <host> <git-ref> -- <command...>
# Example: scripts/linux-runner/run.sh pro origin/main -- cargo test --workspace --release --locked \
#            --manifest-path scad-modeler/rust/Cargo.toml
# The checkout lands in ~/scad-rust-runner/src/<sha> on the host (replaced on every run) and is the
# container's /work. ~/scad-rust-runner/out on the host is the container's /out and is kept between
# runs: write logs and mutants.out there. Cargo registry and target are named volumes
# (scad-rust-runner-registry, scad-rust-runner-target), so rebuilds are incremental.
# Exit code: the command's own exit code (also printed); 2 for usage errors.
set -euo pipefail

usage() { sed -n '2,3p' "$0" >&2; exit 2; }
CPUS=6 MEMORY=6g ALLOW_P340=0
while [ $# -gt 0 ]; do
  case "$1" in
    --allow-p340) ALLOW_P340=1; shift ;;
    --cpus) CPUS="${2:?}"; shift 2 ;;
    --memory) MEMORY="${2:?}"; shift 2 ;;
    -h|--help) usage ;;
    *) break ;;
  esac
done
[ $# -ge 4 ] && [ "$3" = "--" ] || usage
HOST="$1" REF="$2"; shift 3

NICE=""
if [ "$HOST" = "p340" ]; then
  # p340 is a loaded production server: opt-in only, capped and niced
  [ "$ALLOW_P340" = 1 ] || { echo "refusing host p340 (production); pass --allow-p340 to override" >&2; exit 2; }
  [ "${CPUS%.*}" -le 4 ] 2>/dev/null || CPUS=4
  NICE="nice -n 19"
fi

HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
ROOT="$(git -C "$HERE" rev-parse --show-toplevel)"  # archive from the top: from a subdirectory git archives only that subtree
SHA="$(git -C "$ROOT" rev-parse --verify "$REF^{commit}")"
TAG="scad-rust-runner:$(shasum -a 256 "$HERE/Dockerfile" 2>/dev/null || sha256sum "$HERE/Dockerfile")"
TAG="${TAG%% *}"; TAG="${TAG:0:30}"  # image tag follows the Dockerfile's content
SRC="scad-rust-runner/src/$SHA"  # shortcut: two runs of the same commit share (and reset) this tree; key it per run if that is ever needed
REMOTE_PATH='export PATH="$HOME/.orbstack/bin:/usr/local/bin:/opt/homebrew/bin:$PATH"'

if ! ssh "$HOST" "$REMOTE_PATH; docker image inspect $TAG >/dev/null 2>&1"; then
  echo "== building $TAG on $HOST" >&2
  ssh "$HOST" "$REMOTE_PATH; docker build -t $TAG -" < "$HERE/Dockerfile" >&2
fi

echo "== syncing $REF ($SHA) to $HOST:~/$SRC" >&2
# tar -m: files get the extraction time. git archive stamps them with the commit time, so with
# the shared target volume cargo would keep a newer build of another commit as fresh.
git -C "$ROOT" archive --format=tar "$SHA" \
  | ssh "$HOST" "rm -rf ~/$SRC && mkdir -p ~/$SRC ~/scad-rust-runner/out && tar -xmf - -C ~/$SRC"

CMD="$(printf '%q ' "$@")"
echo "== running on $HOST (cpus $CPUS, memory $MEMORY): $CMD" >&2
START=$(date +%s)
set +e
ssh "$HOST" "$REMOTE_PATH; docker run --rm --init --cpus $CPUS --memory $MEMORY \
  --name scad-rust-runner-${SHA:0:8}-\$\$ \
  -v scad-rust-runner-registry:/opt/cargo/registry -v scad-rust-runner-target:/target \
  -v \"\$HOME/$SRC\":/work -v \"\$HOME/scad-rust-runner/out\":/out $TAG $NICE xvfb-run -a bash -c $(printf '%q' "$CMD")"
RC=$?
set -e
echo "== exit code $RC after $(( $(date +%s) - START ))s" >&2
exit "$RC"
