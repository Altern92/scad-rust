#!/bin/sh
# AC-R31.3: a PR that changes Rust source under scad-modeler/rust/crates/*/src must add a #[test], so the
# fix comes with a test that can fail on the old code. Whether it fails on the old code and has a negative
# case or killed mutant is a review item (.github/pull_request_template.md, docs/ci-policy.md §3).
# Usage: scripts/check-fix-has-test.sh BASE_REF   (from the repository root; compares BASE_REF...HEAD)
# Exit 0 ok or no source change, 1 source changed without a new #[test], 4 usage or git error.
set -u
[ "$#" -eq 1 ] || { echo 'usage: check-fix-has-test.sh BASE_REF' >&2; exit 4; }
changed=$(git diff --name-only "$1...HEAD" -- 'scad-modeler/rust/crates/*/src/*.rs') || exit 4
[ -n "$changed" ] || { echo 'no Rust source change'; exit 0; }
added=$(git diff "$1...HEAD" -- '*.rs') || exit 4
if printf '%s\n' "$added" | grep -Eq '^\+[[:space:]]*#\[test\]'; then
    echo 'Rust source changed and a #[test] was added'; exit 0
fi
printf 'FAIL: Rust source changed but no #[test] was added (AC-R31.3):\n%s\n' "$changed" >&2
echo 'Add a test that fails on the old code, or label the PR no-behaviour-change and re-run this job.' >&2
exit 1
