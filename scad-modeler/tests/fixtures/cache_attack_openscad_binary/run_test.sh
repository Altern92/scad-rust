#!/usr/bin/env bash
# H3 attack 4: the OpenSCAD binary at the same $OPENSCAD path is replaced by one that renders the part
# wider (a wrapper that adds -D W=30). Once with a new --version string, once with the same one: either
# way the warm render cache must not serve the old mesh. Fresh verdict FAIL, stale cached render PASS.
set -uo pipefail
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
real=${OPENSCAD:-$(command -v openscad)}
[ -x "$real" ] || die "no OpenSCAD binary"
P="$t/p"; mkdir -p "$P/parts"
printf '// EXPECTED_BBOX: [20, 10, 5]\n// EXPECTED_THROUGH_HOLES: 0\nW = 20;\ncube([W, 10, 5]);\n' > "$P/parts/plate.scad"
wrapper="$t/openscad"
honest() { printf '#!/bin/sh\nexec "%s" "$@"\n' "$real" > "$wrapper"; chmod +x "$wrapper"; }
# $1 = the --version line, or empty to pass --version through to the real binary
wider() {
    { printf '#!/bin/sh\n'
      [ -n "$1" ] && printf 'if [ "$1" = "--version" ]; then echo "%s"; exit 0; fi\n' "$1"
      printf 'exec "%s" -D W=30 "$@"\n' "$real"; } > "$wrapper"; chmod +x "$wrapper"; }
run() { (cd "$P" && OPENSCAD="$wrapper" "$SCAD_CHECK_BIN" validate --all 2>&1); }
for version in "OpenSCAD version 2099.01.01" ""; do
    rm -rf "$P/build"; honest
    run >/dev/null
    out=$(run)
    grep -q 'dimensions=PASS' <<< "$out" || die "baseline dimensions not PASS"
    grep -q '^CACHED: build/plate.stl' <<< "$out" || die "warm run did not reuse the render cache"
    wider "$version"
    out=$(run)
    grep -q '^CACHED: build/plate.stl' <<< "$out" && die "replaced OpenSCAD (version '${version:-unchanged}') served from the render cache"
    grep -q 'dimensions=FAIL' <<< "$out" || die "replaced OpenSCAD (version '${version:-unchanged}') did not give the fresh FAIL"
    warm="$out"
    rm -rf "$P/build"
    cold=$(run)
    grep '^CHECK_RESULT ' <<< "$warm" > "$t/warm.verdicts"
    grep '^CHECK_RESULT ' <<< "$cold" > "$t/cold.verdicts"
    cmp -s "$t/warm.verdicts" "$t/cold.verdicts" || die "changed-tool warm verdicts differ from cold (version '${version:-unchanged}')"
done
echo "cache_attack_openscad_binary: new version string and same-version different binary both miss"
