#!/bin/sh
# Refuse all project symlinks so neither project code nor output can reach host secrets.
set -eu
[ "$#" -eq 2 ] || exit 2
src=$1 dst=$2
links=$(find "$src" -type l -print -quit) || exit 1
if [ -n "$links" ]; then
  echo "project contains a symlink" >&2
  exit 1
fi
hardlinks=$(find "$src" -type f -links +1 -print -quit) || exit 1
if [ -n "$hardlinks" ]; then
  echo "project contains a hard-linked regular file" >&2
  exit 1
fi
cp -R "$src"/. "$dst"/
# The build directory belongs to this validation run. Never carry a project's
# pre-existing validation state into the signing step.
rm -rf -- "$dst/build"
mkdir -- "$dst/build"
