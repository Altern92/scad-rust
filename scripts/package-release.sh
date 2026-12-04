#!/usr/bin/env bash
# usage: package-release.sh BINARY VERSION PLATFORM OUT_DIR
# Builds scad-check-VERSION-PLATFORM.tar.gz (+ .sha256): the three skills with the binary at
# scad-modeler/bin/scad-check, where it finds references/, templates/ and rules_manifest.yaml.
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
mkdir -p "$dest/scad-modeler/bin"; cp "$bin" "$dest/scad-modeler/bin/scad-check"; chmod 755 "$dest/scad-modeler/bin/scad-check"
cp "$root"/{INCIDENTS.json,install.sh,LICENSE,README.md,CHANGELOG.md} "$dest/"
[ -d "$root/references" ] && cp -R "$root/references" "$dest/"
mkdir -p "$out"
tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
(cd "$out" && { command -v sha256sum >/dev/null && sha256sum "$name.tar.gz" || shasum -a 256 "$name.tar.gz"; } > "$name.tar.gz.sha256")
echo "$out/$name.tar.gz"
