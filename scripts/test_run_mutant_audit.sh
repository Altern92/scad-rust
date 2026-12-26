#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)"
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
mkdir -p "$t/bin" "$t/work/mutants.out"
cat > "$t/bin/cargo" <<'STUB'
#!/usr/bin/env bash
printf '%s\n' "$*" > "$CARGO_ARGS"
exit "${CARGO_RC:?}"
STUB
chmod +x "$t/bin/cargo"
printf 'diff --git a/src/lib.rs b/src/lib.rs\n' > "$t/changes.diff"

run_case() {
  local code=$1 expected=$2 lists=${3:-filled}
  if [ "$lists" = filled ]; then
    printf 'mutant_%s\n' "$code" > "$t/work/mutants.out/missed.txt"
    printf 'timeout_%s\n' "$code" > "$t/work/mutants.out/timeout.txt"
  fi
  : > "$t/summary"
  local actual=0
  (cd "$t/work" && PATH="$t/bin:$PATH" CARGO_ARGS="$t/args" CARGO_RC="$code" GITHUB_STEP_SUMMARY="$t/summary" \
    bash "$ROOT/scripts/run-mutant-audit.sh" "$t/changes.diff" 3/8) > "$t/stdout" 2>&1 || actual=$?
  [ "$actual" -eq "$expected" ] || { echo "code $code returned $actual, expected $expected" >&2; exit 1; }
  [ "$(cat "$t/args")" = "mutants --in-place --in-diff $t/changes.diff --shard 3/8 --profile release --test-tool nextest -- --profile ci" ] || {
    echo "unexpected cargo-mutants arguments for code $code" >&2; exit 1;
  }
}

run_case 0 0
run_case 2 0
grep -Fq 'mutant_2' "$t/summary" || { echo 'missed mutant list absent from summary' >&2; exit 1; }
grep -Fq '::warning::' "$t/stdout" || { echo 'missed mutant warning annotation absent' >&2; exit 1; }
run_case 3 0
grep -Fq 'timeout_3' "$t/summary" || { echo 'timeout list absent from summary' >&2; exit 1; }
grep -Fq 'mutant_3' "$t/summary" || { echo 'missed list absent when timeout also exists' >&2; exit 1; }
grep -Fq '1 missed mutant(s) and 1 timed out mutant(s)' "$t/stdout" || { echo 'combined warning counts absent' >&2; exit 1; }
grep -Fq '::warning::' "$t/stdout" || { echo 'timeout warning annotation absent' >&2; exit 1; }

: > "$t/work/mutants.out/missed.txt"
: > "$t/work/mutants.out/timeout.txt"
run_case 2 0 empty
if grep -Fq '###' "$t/summary"; then
  echo 'empty lists produced summary headings' >&2; exit 1
fi
grep -Fq '0 missed mutant(s) and 0 timed out mutant(s)' "$t/stdout" || { echo 'empty-list counts absent' >&2; exit 1; }
run_case 4 4

: > "$t/empty.diff"
: > "$t/summary"
rm -f "$t/args"
(cd "$t/work" && PATH="$t/bin:$PATH" CARGO_ARGS="$t/args" CARGO_RC=4 GITHUB_STEP_SUMMARY="$t/summary" \
  bash "$ROOT/scripts/run-mutant-audit.sh" "$t/empty.diff" 3/8)
[ ! -e "$t/args" ] || { echo 'empty diff unexpectedly invoked cargo' >&2; exit 1; }
grep -Fq 'No Rust diff' "$t/summary" || { echo 'empty diff not recorded in summary' >&2; exit 1; }
echo 'test_run_mutant_audit: status handling, arguments, and empty diff'
