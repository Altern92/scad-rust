#!/usr/bin/env bash
# Copy every project in corpus.tsv to an isolated directory for validation.
# The source trees are never written to. Complete rsync copies preserve imported
# meshes, including STL files already present under build/.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MANIFEST="${CORPUS_MANIFEST:-$SCRIPT_DIR/corpus.tsv}"
DRY_RUN=0
DEST_ROOT=""

usage() {
    cat <<'EOF'
Usage: corpus_sync.sh [--dry-run] [--dest DIRECTORY]

Copies all projects listed in corpus.tsv into separate child directories.
Without --dest, an isolated temporary directory is created and printed.
--dry-run lists rsync changes without creating or modifying any destination.
EOF
}

while (($#)); do
    case "$1" in
        --dry-run) DRY_RUN=1; shift ;;
        --dest)
            (($# >= 2)) || { echo "--dest needs a directory" >&2; exit 2; }
            DEST_ROOT="$2"; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "Unknown argument: $1" >&2; usage >&2; exit 2 ;;
    esac
done

[[ -f "$MANIFEST" ]] || { echo "Missing corpus manifest: $MANIFEST" >&2; exit 2; }
command -v rsync >/dev/null || { echo "rsync is required" >&2; exit 2; }
command -v python3 >/dev/null || { echo "python3 is required for canonical path checks" >&2; exit 2; }

canonical() {
    python3 -c 'import os,sys; print(os.path.realpath(sys.argv[1]))' "$1"
}
overlaps() {
    local left="$1" right="$2"
    [[ "$left" == "$right" || "$left" == "$right"/* || "$right" == "$left"/* ]]
}

# Validate every source and all output paths before creating a destination.
declare -a SOURCES=() NAMES=() MODES=()
while IFS=$'\t' read -r project mode || [[ -n "${project:-}" ]]; do
    [[ -z "${project:-}" || "$project" == \#* ]] && continue
    [[ -n "${mode:-}" ]] || { echo "Missing mode for project: $project" >&2; exit 2; }
    case "$project" in
        "~") source="$HOME" ;;
        "~/"*) source="$HOME/${project#\~/}" ;;
        /*) source="$project" ;;
        *) echo "Project path must be absolute or start with ~/: $project" >&2; exit 2 ;;
    esac
    [[ -d "$source" ]] || { echo "Project directory does not exist: $source" >&2; exit 1; }
    source="$(canonical "$source")"
    [[ -f "$source/assembly.scad" ]] || { echo "Project has no assembly.scad: $source" >&2; exit 1; }
    if [[ -L "$source/build" ]] || { [[ -d "$source/build" ]] && find "$source/build" -type l -print -quit | grep -q .; }; then
        echo "Refusing project with symlinks under build/: $source" >&2
        exit 1
    fi
    name="$(basename "$source")"
    if (( ${#NAMES[@]} > 0 )); then
        for existing_name in "${NAMES[@]}"; do
            if [[ "$existing_name" == "$name" ]]; then
                echo "Duplicate project basename would merge copies: $name" >&2
                exit 2
            fi
        done
    fi
    SOURCES+=("$source")
    NAMES+=("$name")
    MODES+=("$mode")
done < "$MANIFEST"

(( ${#SOURCES[@]} > 0 )) || { echo "No projects found in $MANIFEST" >&2; exit 1; }

if ((DRY_RUN)); then
    if [[ -z "$DEST_ROOT" ]]; then
        DEST_ROOT="${TMPDIR:-/tmp}/scad-corpus-preview"
    fi
    echo "Dry run; no source or destination files will be changed. Destination: $DEST_ROOT"
else
    if [[ -z "$DEST_ROOT" ]]; then
        tmp_base="$(canonical "${TMPDIR:-/tmp}")"
        for source in "${SOURCES[@]}"; do
            if overlaps "$tmp_base" "$source"; then
                echo "TMPDIR overlaps a source project: $tmp_base <-> $source" >&2
                exit 2
            fi
        done
        DEST_ROOT="$(mktemp -d "$tmp_base/scad-corpus.XXXXXX")"
    else
        if [[ -e "$DEST_ROOT" ]] && [[ -n "$(find "$DEST_ROOT" -mindepth 1 -maxdepth 1 -print -quit 2>/dev/null)" ]]; then
            echo "Destination must not contain files: $DEST_ROOT" >&2
            exit 2
        fi
    fi
fi

DEST_CANONICAL="$(canonical "$DEST_ROOT")"
for i in "${!SOURCES[@]}"; do
    source="${SOURCES[$i]}"
    dest="$DEST_CANONICAL/${NAMES[$i]}"
    for other_source in "${SOURCES[@]}"; do
        if overlaps "$DEST_CANONICAL" "$other_source" || overlaps "$dest" "$other_source"; then
            echo "Destination overlaps a source project: $DEST_CANONICAL <-> $other_source" >&2
            exit 2
        fi
    done
done
if ((!DRY_RUN)); then
    mkdir -p "$DEST_ROOT"
    echo "CORPUS_DIR=$DEST_ROOT"
fi

count=0
for i in "${!SOURCES[@]}"; do
    source="${SOURCES[$i]}"
    project="${source}"
    mode="${MODES[$i]}"
    dest="$DEST_CANONICAL/${NAMES[$i]}"
    echo "$project -> $dest (mode $mode)"
    if ((DRY_RUN)); then
        rsync -a --dry-run --itemize-changes "$source/" "$dest/" >/dev/null
    else
        mkdir -p "$dest"
        rsync -a "$source/" "$dest/"
    fi
    count=$((count + 1))
done

((count > 0)) || { echo "No projects found in $MANIFEST" >&2; exit 1; }
echo "Projects: $count"
