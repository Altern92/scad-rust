#!/usr/bin/env bash
set -uo pipefail
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../.." && pwd)
bench="$repo/bench/ab_compare.sh"
project="$repo/scad-modeler/examples/minimal_fit"
bin=${SCAD_CHECK_BIN:-"${CARGO_TARGET_DIR:-$repo/scad-modeler/rust/target}/debug/scad-check"}
tmp=$(mktemp -d) || exit 1
trap 'rm -rf "$tmp"' EXIT
die() { printf '%s\n' "$1" >&2; printf '%s\n' "$out" >&2; exit 1; }
[[ -x "$bin" ]] || { printf 'scad-check binary not found: %s\n' "$bin" >&2; exit 1; }

out=$(bash "$bench" --a "$bin" --b "$bin" "$project" 2>&1); rc=$?
[ "$rc" -eq 0 ] || die "same-binary comparison: expected exit 0, got $rc"
grep -q <<< "$out" "$project: same" || die "same-binary comparison did not report same"

cat > "$tmp/wrapper" <<'WRAPPER'
#!/usr/bin/env bash
set -uo pipefail
raw=$(mktemp) || exit 1
trap 'rm -f "$raw"' EXIT
"$REAL_SCAD_CHECK_BIN" "$@" >"$raw" 2>&1
rc=$?
awk '!done && /^CHECK_RESULT [^=]+=PASS/ { sub(/=PASS/, "=FAIL"); done = 1 } 1' "$raw"
exit "$rc"
WRAPPER
chmod +x "$tmp/wrapper"
out=$(REAL_SCAD_CHECK_BIN="$bin" bash "$bench" --a "$bin" --b "$tmp/wrapper" "$project" 2>&1); rc=$?
[ "$rc" -eq 3 ] || die "mutant comparison: expected exit 3, got $rc"
grep -q <<< "$out" "$project: [0-9][0-9]* lines differ" || die "mutant comparison did not report differing lines"
grep -q <<< "$out" 'CHECK_RESULT .*PASS' || die "diff lacks A CHECK_RESULT PASS line"
grep -q <<< "$out" 'CHECK_RESULT .*FAIL' || die "diff lacks rewritten CHECK_RESULT FAIL line"

out=$(bash "$bench" --a "$bin" --b "$bin" "$tmp/no-such-project" 2>&1); rc=$?
[ "$rc" -eq 2 ] || die "unrunnable project: expected exit 2, got $rc"
out=$(bash "$bench" --a "$bin" --b "$bin" 2>&1); rc=$?
[ "$rc" -eq 4 ] || die "bad arguments: expected exit 4, got $rc"
exit 0
