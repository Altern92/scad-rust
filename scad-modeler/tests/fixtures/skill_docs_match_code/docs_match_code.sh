#!/bin/sh
# Verify documented script paths exist and documented flags occur in the implementation.
set -eu
root=$1
tmp=${TMPDIR:-/tmp}/docs_match_code.$$
trap 'rm -rf "$tmp"' EXIT HUP INT TERM
mkdir -p "$tmp"
find "$root/openscad-cad" "$root/openscad-organic" -type f -name '*.md' 2>/dev/null > "$tmp/docs"
find "$root/scad-modeler" \( -path "$root/scad-modeler/tests" -o -path "$root/scad-modeler/tests-py" -o -path "$root/scad-modeler/rust" \) -prune -o -type f -name '*.md' -print 2>/dev/null >> "$tmp/docs"
cli_help=$("$SCAD_CHECK_BIN" --help)
while IFS= read -r doc; do
    while IFS= read -r ref; do
        [ -n "$ref" ] || continue
        name=${ref##*/}
        impl=$(find "$root/scad-modeler/scripts" "$root/scad-modeler/hooks" "$root/scad-modeler/gen" "$root/openscad-cad" "$root/scad-modeler" "$root/openscad-organic" -type f -name "$name" -print -quit 2>/dev/null)
        [ -n "$impl" ] || { echo "$doc: names $name, which is not in the repo" >&2; exit 1; }
        impl_help=
        if grep -Fq 'exec "$binary" validate "$@"' "$impl"; then
            impl_help=$("$SCAD_CHECK_BIN" validate --help 2>&1)
        fi
        while IFS= read -r flag; do
            [ -n "$flag" ] || continue
            if [ -n "$impl_help" ]; then
                grep -Fq -- "$flag" <<EOF
$impl_help
EOF
            else
                grep -Fq -- "$flag" "$impl"
            fi || { echo "$doc: $name $flag -- flag not in $impl" >&2; exit 1; }
        done <<EOF
$(grep "scripts/$name" "$doc" | grep -oE -- '--[a-z][a-z0-9-]*' | sort -u || true)
EOF
    done <<EOF
$(grep -Eo 'scripts/[A-Za-z0-9_]+\.(py|sh)' "$doc" | sort -u || true)
EOF
    while IFS= read -r command; do
        [ -n "$command" ] || continue
        if [ "$command" = stl-extent ]; then
            command_help=stl-extent
        else
            command_help=$("$SCAD_CHECK_BIN" "$command" --help 2>&1) || { echo "$doc: unknown scad-check command $command" >&2; exit 1; }
        fi
        if [ "$command" = incidents ]; then
            command_help="$command_help
$("$SCAD_CHECK_BIN" incidents add --help 2>&1)"
        fi
        grep -Eq "^[[:space:]]*$command([[:space:]]|$)" <<EOF
$cli_help
EOF
        doc_pattern="scad-check[[:space:]]+$command[[:space:]]+--"
        [ "$command" != incidents ] || doc_pattern='scad-check[[:space:]]+incidents[[:space:]]+add[[:space:]]+--'
        grep -E "$doc_pattern" "$doc" | grep -oE -- '--[a-z][a-z0-9-]*' | sort -u | while IFS= read -r flag; do
            [ -n "$flag" ] || continue
            grep -Fq -- "$flag" <<EOF
$command_help
EOF
            [ "$?" -eq 0 ] || { echo "$doc: $command $flag is not in its CLI help" >&2; exit 1; }
        done
    done <<EOF
$(grep -Eo 'scad-check [a-z][a-z-]+' "$doc" | awk '{print $2}' | sort -u || true)
EOF
done < "$tmp/docs"
echo "OK: documentation script references resolve"
