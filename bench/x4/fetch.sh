#!/bin/sh
# Fetch the public NIST AMMT X4 meshes into SCAD_X4_DIR and verify their published SHA-256.
set -eu

DATA=${SCAD_X4_DIR:-}
[ -n "$DATA" ] || { echo 'SCAD_X4_DIR must name the dataset directory' >&2; exit 4; }
command -v curl >/dev/null 2>&1 || { echo 'curl is required' >&2; exit 4; }
command -v unzip >/dev/null 2>&1 || { echo 'unzip is required' >&2; exit 4; }
if command -v sha256sum >/dev/null 2>&1; then
    sha() { sha256sum "$1" | cut -d' ' -f1; }
else
    sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
fi

fetch_verified() {
    name=$1
    url=$2
    expected=$3
    path=$DATA/$name
    sidecar=$path.sha256
    curl -fL --retry 2 -o "$sidecar.part" "$url.sha256"
    want=$(tr -d '[:space:]' < "$sidecar.part")
    if [ "${#want}" -ne 64 ] || [ "$want" != "$expected" ]; then
        rm -f "$sidecar.part"
        echo "unexpected published SHA-256 sidecar for $name" >&2
        return 1
    fi
    mv "$sidecar.part" "$sidecar"
    if [ ! -f "$path" ] || [ "$(sha "$path")" != "$want" ]; then
        tmp=$path.part
        rm -f "$tmp"
        curl -fL --retry 2 -o "$tmp" "$url"
        actual=$(sha "$tmp")
        if [ "$actual" != "$want" ]; then
            rm -f "$tmp"
            echo "SHA-256 mismatch for $name: $actual" >&2
            return 1
        fi
        mv "$tmp" "$path"
    fi
}

mkdir -p "$DATA/surface"
fetch_verified 'OverhangPart_9x5x5mm.STL' \
    'https://data.nist.gov/od/ds/mds2-2291/OverhangPart_9x5x5mm.STL' \
    'd9fc086ca8c0bc3722709e5c03a39c5c1cf60553845ff62f5699780e1d3c1734'
fetch_verified 'OverhangPartX4 Part1 Surface_cleaned.zip' \
    'https://data.nist.gov/od/ds/ark:/88434/mds2-2291/OverhangPartX4%20Part1%20Surface_cleaned.zip' \
    'd31dd4b72101cde9ec7422a74b4e1b2c87c21c0e92e1ee9ba71a54e18904f583'

surface="$DATA/surface/OverhangPartX4 Part1 Surface_cleaned.stl"
if [ ! -f "$surface" ]; then
    unzip -o "$DATA/OverhangPartX4 Part1 Surface_cleaned.zip" -d "$DATA/surface" >/dev/null
fi
[ -f "$surface" ] || { echo 'NIST CT surface STL was not extracted' >&2; exit 1; }
printf 'NIST AMMT X4 data verified in %s\n' "$DATA"
