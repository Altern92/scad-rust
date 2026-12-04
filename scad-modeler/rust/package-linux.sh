#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 2 ]]; then
    printf 'Usage: %s <scad-check Linux x64 binary> <destination>\n' "$0" >&2
    exit 2
fi

binary=$(realpath -- "$1")
script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
skill_dir=$(dirname -- "$script_dir")
destination=$(mkdir -p -- "$2" && cd -- "$2" && pwd)

header=$(LC_ALL=C readelf -h -- "$binary")
if [[ "$header" != *"ELF64"* || "$header" != *"Advanced Micro Devices X86-64"* ]]; then
    printf 'The Linux package requires an ELF x64 executable\n' >&2
    exit 2
fi

version=$("$binary" --version)
if [[ "$version" =~ ^scad-check[[:space:]]+([0-9]+\.[0-9]+\.[0-9]+([+-][A-Za-z0-9.-]+)?)$ ]]; then
    name="scad-check-${BASH_REMATCH[1]}-linux-x64"
else
    printf 'Cannot determine the scad-check release version\n' >&2
    exit 2
fi

stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
root="$stage/$name"
mkdir -p -- "$root/bin"
install -m 755 -- "$binary" "$root/bin/scad-check"
cp -r -- "$skill_dir/references" "$skill_dir/templates" "$root/"
cp -- "$skill_dir/rules_manifest.yaml" "$skill_dir/../LICENSE" "$root/"
tar -czf "$destination/$name.tar.gz" -C "$stage" "$name"
(
    cd -- "$destination"
    sha256sum "$name.tar.gz" > "$name.tar.gz.sha256"
)
printf '%s\n' "$destination/$name.tar.gz"
