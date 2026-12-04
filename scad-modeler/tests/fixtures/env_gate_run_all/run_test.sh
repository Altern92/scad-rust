#!/bin/sh
# The Rust environment gate must run before run_all starts any fixture.
set -eu
[ -n "${SCAD_RUN_ALL_META:-}" ] && exit 0
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
cat > "$tmp/scad-check" <<'BIN'
#!/bin/sh
printf '%s\n' 'CHECK_RESULT env=FAIL' 'STOP: OpenSCAD unavailable' 'Fix the environment.'
exit 5
BIN
chmod +x "$tmp/scad-check"
if out=$(SCAD_RUN_ALL_META=1 SCAD_CHECK_BIN="$tmp/scad-check" bash "$SCAD_MODELER_SCRIPTS/../tests/run_all.sh" 2>&1); then rc=0; else rc=$?; fi
[ "$rc" -eq 5 ] || { echo "run_all exit $rc, expected 5" >&2; echo "$out" >&2; exit 1; }
printf '%s\n' "$out" | grep -q '^CHECK_RESULT env=FAIL' || { echo "missing env=FAIL" >&2; echo "$out" >&2; exit 1; }
printf '%s\n' "$out" | grep -q 'Fix the environment' || { echo "missing environment fix" >&2; echo "$out" >&2; exit 1; }
if printf '%s\n' "$out" | grep -q '^--- '; then echo "fixtures ran despite the failed gate" >&2; exit 1; fi
