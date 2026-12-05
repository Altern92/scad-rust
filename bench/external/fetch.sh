#!/bin/sh
# Download the external benchmark files listed in cases.tsv and check their SHA-256.
# Files go to $SCAD_BENCH_DATA (default: ../datasets next to the repository), never into the repo.
# Downloaded files are data only: nothing from them is executed.
# Exit 0 when every file is present with the pinned hash, 1 on any download or hash failure, 4 on usage.
set -u

HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO=$(CDPATH= cd -- "$HERE/../.." && pwd)
DATA=${SCAD_BENCH_DATA:-$REPO/../datasets}
case ${1:-} in
    '') ;;
    -h|--help) echo 'usage: fetch.sh   (SCAD_BENCH_DATA selects the data directory)'; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 4 ;;
esac
command -v curl >/dev/null || { echo 'curl is required' >&2; exit 4; }
if command -v sha256sum >/dev/null; then sha() { sha256sum "$1" | cut -d' ' -f1; }
else sha() { shasum -a 256 "$1" | cut -d' ' -f1; }; fi
mkdir -p "$DATA" || exit 4

ok=0; got=0; bad=0
# One download per file; several cases share a file.
for line in $(awk -F'\t' 'NR > 1 { print $3 "|" $4 "|" $5 }' "$HERE/cases.tsv" | sort -u); do
    file=${line%%|*}; rest=${line#*|}; url=${rest%%|*}; want=${rest#*|}
    dest=$DATA/$file
    if [ -f "$dest" ] && [ "$(sha "$dest")" = "$want" ]; then ok=$((ok + 1)); continue; fi
    mkdir -p "$(dirname -- "$dest")" || exit 4
    tmp=$dest.part
    if curl -fsSL --retry 2 -m 120 -o "$tmp" "$url" && [ "$(sha "$tmp")" = "$want" ]; then
        mv "$tmp" "$dest"; got=$((got + 1))
    else
        rm -f "$tmp"; bad=$((bad + 1)); printf 'FAIL  %s (%s)\n' "$file" "$url" >&2
    fi
done
printf '%s present, %s downloaded, %s failed; data in %s\n' "$ok" "$got" "$bad" "$DATA"
[ "$bad" -eq 0 ]
