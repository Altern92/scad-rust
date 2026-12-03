#!/usr/bin/env bash
# Anthropic skill best practices: a reference file over 100 lines needs a table of contents,
# because an agent may preview it with head and never see the rest. Each workflow_details.md
# must list every '## ' heading in its '## Contents' block, in order, and the check must fail
# on a heading the contents omit.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-/Users/gytismiliauskas/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}
R="$(cd "$SCAD_MODELER_SCRIPTS/../.." && pwd)"
check() {
    file=$1
    grep -q '^## Contents$' "$file" || { echo "$file: no '## Contents' block before the first section" >&2; return 1; }
    heads=$(awk '/^## / && $0 != "## Contents" { print substr($0, 4) }' "$file")
    listed=$(awk '
        /^## Contents$/ { in_contents=1; next }
        /^## / { if (in_contents) exit; next }
        in_contents && /^- / { print substr($0, 3) }
    ' "$file")
    [ "$listed" = "$heads" ] || {
        echo "$file: contents do not match the ordered level-two headings" >&2
        return 1
    }
}
n=0
for f in "$R"/scad-modeler/references/workflow_details.md "$R"/openscad-cad/references/workflow_details.md; do
    [ -f "$f" ] || { echo "missing $f" >&2; exit 1; }
    check "$f" || exit 1; n=$((n + 1))
done
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
cp "$R/scad-modeler/references/workflow_details.md" "$tmp/w.md"; printf '\n## Unlisted section\nx\n' >> "$tmp/w.md"
check "$tmp/w.md" 2>/dev/null && { echo "an unlisted heading was not caught" >&2; exit 1; }
exit 0
