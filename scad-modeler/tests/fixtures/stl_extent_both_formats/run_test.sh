#!/usr/bin/env bash
# stl_extent must read BOTH STL encodings, because OpenSCAD chooses.
#
# This exists because the first version of the tripwire that uses it parsed the
# file as binary and assumed a 4-byte triangle count at offset 80. OpenSCAD
# writes ASCII STL by default ("solid OpenSCAD_Model"), so the parser read the
# ASCII body as a count (943009847), raised, and the shell call -- wrapped in
# "|| echo 0" -- turned that into a silent "nothing is suspicious". The tripwire
# then detected nothing at all, and the only reason it was caught is that the
# case it was built for was re-measured: server_rack_modular_v4 again reported
# all 136 collision pairs at an identical 170.000mm (INCIDENTS.md, 2026-09-12).
#
# The negative half matters as much as the positive: a tool that reports every
# file as unreadable would also "fail loudly" and be useless.
set -uo pipefail
SCAD_CHECK_BIN=${SCAD_CHECK_BIN:-${CARGO_TARGET_DIR:-$HOME/Github/Claude_Code_SCAD_Skill/target-tests2}/release/scad-check}

work=$(mktemp -d)
cd "$work"

# 1. ASCII, as OpenSCAD writes it by default
printf 'cube([10, 20, 30]);\n' > m.scad
"${OPENSCAD:-openscad}" --backend=Manifold --export-format asciistl -o ascii.stl m.scad >/dev/null 2>&1
head -c 5 ascii.stl | grep -q "solid" || {
    echo "fixture precondition failed: OpenSCAD did not write an ASCII STL" >&2
    rm -rf "$work"; exit 1; }

# 2. the same geometry rendered directly as binary STL
"${OPENSCAD:-openscad}" --backend=Manifold --export-format binstl -o binary.stl m.scad >/dev/null 2>&1
head -c 5 binary.stl | grep -q "solid" && {
    echo "fixture precondition failed: the 'binary' file is still ASCII" >&2
    rm -rf "$work"; exit 1; }

a=$("$SCAD_CHECK_BIN" stl-extent ascii.stl) || {
    echo "stl_extent failed on an ASCII STL" >&2; rm -rf "$work"; exit 1; }
b=$("$SCAD_CHECK_BIN" stl-extent binary.stl) || {
    echo "stl_extent failed on a binary STL" >&2; rm -rf "$work"; exit 1; }

# Both must report 10 x 20 x 30, whichever way the file was encoded.
for got in "$a" "$b"; do
    set -- $got
    if [ "$1" != "10.000000" ] || [ "$2" != "20.000000" ] || [ "$3" != "30.000000" ]; then
        echo "expected 10 20 30, got: $got" >&2
        rm -rf "$work"; exit 1
    fi
done

# 3. garbage in must be an error, never a number
printf 'not an stl at all\n' > junk.stl
if "$SCAD_CHECK_BIN" stl-extent junk.stl >/dev/null 2>&1; then
    echo "stl_extent returned success on a non-STL file" >&2
    rm -rf "$work"; exit 1
fi

rm -rf "$work"
exit 0
