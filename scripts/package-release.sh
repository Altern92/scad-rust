#!/usr/bin/env bash
# usage: package-release.sh BINARY VERSION PLATFORM OUT_DIR
# Builds a platform release archive (+ .sha256): the three skills with scad-check under scad-modeler/bin.
set -euo pipefail
bin=$1 version=$2 platform=$3 out=$4
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
name="scad-check-$version-$platform"
stage=$(mktemp -d); trap 'rm -rf "$stage"' EXIT
dest="$stage/$name"; mkdir -p "$dest"
cp -R "$root/openscad-cad" "$root/openscad-organic" "$dest/"
mkdir -p "$dest/scad-modeler"
for item in "$root"/scad-modeler/*; do
    case "$(basename "$item")" in rust|tests|tests-py|bin) ;; *) cp -R "$item" "$dest/scad-modeler/" ;; esac
done
mkdir -p "$dest/scad-modeler/bin"
if [[ "$platform" == windows-* ]]; then
    cp "$bin" "$dest/scad-modeler/bin/scad-check.exe"
    cp "$root/install.ps1" "$dest/"
else
    cp "$bin" "$dest/scad-modeler/bin/scad-check"
    chmod 755 "$dest/scad-modeler/bin/scad-check"
fi
cp "$root"/{INCIDENTS.json,install.sh,LICENSE,README.md,CHANGELOG.md} "$dest/"
[ -d "$root/references" ] && cp -R "$root/references" "$dest/"
mkdir -p "$out"
out=$(cd "$out" && pwd -P)
if [[ "$platform" == windows-* ]]; then
    archive="$out/$name.zip"
    if command -v zip >/dev/null 2>&1; then
        (cd "$stage" && zip -qr "$archive" "$name")
    else
        py=$(command -v python3 || command -v python)  # Windows runners name it python
        # Native Windows Python cannot open Git Bash paths (/tmp/...): hand it a Windows path; members keep "$name/".
        src=$dest; command -v cygpath >/dev/null 2>&1 && src=$(cygpath -w "$dest")
        (cd "$out" && "$py" -m zipfile -c "$name.zip" "$src")
    fi
else
    archive="$out/$name.tar.gz"
    tar -C "$stage" -czf "$archive" "$name"
fi
(cd "$out" && { command -v sha256sum >/dev/null && sha256sum "$(basename "$archive")" || shasum -a 256 "$(basename "$archive")"; } > "$(basename "$archive").sha256")
echo "$archive"
