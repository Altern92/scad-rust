#!/bin/sh
# check-dynamics with a relative --project-dir other than "." must find build/positioned bodies
# (it used to join the project prefix twice and stop with a usage error).
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
bin=${SCAD_CHECK_BIN:-scad-check}
case "$bin" in /*) ;; */*) bin="$PWD/$bin" ;; esac
out=$(cd "$here" && "$bin" check-dynamics --project-dir project 2>&1) && rc=0 || rc=$?
[ "$rc" -eq 0 ] || { echo "dynamics_relative_project: expected exit 0, got $rc" >&2; echo "$out" >&2; exit 1; }
abs=$("$bin" check-dynamics --project-dir "$here/project" 2>&1) || true
[ "$out" = "$abs" ] || { echo "dynamics_relative_project: relative and absolute runs differ" >&2; echo "$out" >&2; echo "$abs" >&2; exit 1; }
echo "dynamics_relative_project: relative project dir finds the bodies"
