#!/usr/bin/env bash
# Reproduce one H4 mutant pass (see bench/H4_MUTANTS.md).
# Usage: H4_OUT=<dir outside the repo> [H4_SHARD=k/n] [H4_CRATE=scad-checks] bench/h4_mutants.sh <checker file stem> [function regex]
# --in-place: scad-checks include_str!s scad-modeler/schema, outside the workspace cargo-mutants copies,
# so run this in a throwaway worktree. Printability lib tests are skipped for other files (~400 s per mutant).
set -euo pipefail
file=$1
re=${2:-}
out=${H4_OUT:?set H4_OUT to a directory outside the repository}
cd "$(dirname "$0")/../scad-modeler/rust"
crate=${H4_CRATE:-scad-checks}  # e.g. H4_CRATE=scad-mesh for feature_discovery
args=(--in-place --profile release -f "crates/$crate/src/$file.rs" --output "$out")
[ -n "$re" ] && args+=(-F "(in |replace )($re)\\b")
[ -n "${H4_SHARD:-}" ] && args+=(--shard "$H4_SHARD")  # k/n, used by .github/workflows/mutant-campaign.yml
skip=()
[ "$file" != printability ] && skip=(--skip printability::)
exec cargo mutants "${args[@]}" -- -- ${skip[@]+"${skip[@]}"}  # macOS bash 3.2: an empty array is unbound under set -u
