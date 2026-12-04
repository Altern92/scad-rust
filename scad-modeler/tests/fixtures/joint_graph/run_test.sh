#!/usr/bin/env bash
# P4 (2026-11-01): D class, 13 incidents -- a part shipped with nothing holding it to the
# rest (side panels with no fastening passed connectivity and dimensions). Every printable
# part of a multi-part project needs >= 1 joint: a joints.json contact or an
# attachments.json entry (part or "to"), or `// NO_JOINT: <reason>`.
set -uo pipefail
J="$SCAD_CHECK_BIN"; V="$SCAD_MODELER_SCRIPTS/validate_scad.sh"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
die() { echo "$1" >&2; echo "${out:-}" >&2; exit 1; }
P="$tmp/p"; mkdir -p "$P/parts"
for n in a b c; do printf '// EXPECTED_BBOX: [5, 5, 5]\n// EXPECTED_THROUGH_HOLES: 0\ncube(5);\n' > "$P/parts/$n.scad"; done
printf '// PREVIEW_FILE: variants side by side\ncube(1);\n' > "$P/parts/preview_x.scad"
printf '{"contacts": [{"pair": ["a", "b"], "joint_type": "bolted"}]}\n' > "$P/joints.json"
AB='{"name": "a_to_b", "part": "a", "to": "b", "at": [2,2,2], "feature": "m3"}, {"name": "b_to_a", "part": "b", "to": "a", "at": [2,2,2], "feature": "m3"}'
printf '[{"name": "c_to_a", "part": "c", "to": "a", "at": [2,2,2], "feature": "m3"}, %s]\n' "$AB" > "$P/attachments.json"
j() { (cd "$P" && "$J" check-joint-graph --project-dir . 2>&1); }

out=$(j); [ $? -eq 0 ] || die "all joined: not PASS"
printf '[%s]\n' "$AB" > "$P/attachments.json"; out=$(j); rc=$?   # (2026-11-07: a, b keep a retention entry)
[ "$rc" -eq 3 ] || die "c unjoined: exit $rc, want 3"
grep -q <<< "$out" 'parts/c.scad' || die "c not named"
grep -q <<< "$out" 'preview_x' && die "PREVIEW_FILE part counted"
sed '1i\
// NO_JOINT: loose tray, sits in the drawer
' "$P/parts/c.scad" > "$P/parts/c.tmp" && mv "$P/parts/c.tmp" "$P/parts/c.scad"
out=$(j); [ $? -eq 0 ] || die "NO_JOINT with reason not accepted"
sed 's#^// NO_JOINT: .*#// NO_JOINT:#' "$P/parts/c.scad" > "$P/parts/c.tmp" && mv "$P/parts/c.tmp" "$P/parts/c.scad"
out=$(j); [ $? -eq 3 ] || die "empty NO_JOINT reason accepted"
sed '/^\/\/ NO_JOINT:/d' "$P/parts/c.scad" > "$P/parts/c.tmp" && mv "$P/parts/c.tmp" "$P/parts/c.scad"
rm "$P/joints.json"; out=$(j); [ $? -eq 3 ] || die "no joint files: not FAIL"
out=$(cd "$P" && bash "$V" --all 2>&1)
grep -q <<< "$out" '^CHECK_RESULT joints=FAIL' || die "validate: no joints=FAIL"
rm "$P/parts/b.scad" "$P/parts/c.scad"; out=$(j); rc=$?
[ "$rc" -eq 0 ] && grep -q <<< "$out" '^SKIP' || die "single part: not SKIP"
exit 0
