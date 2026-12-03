#!/usr/bin/env python3
"""Fast, dependency-free checks for distributable skills and reference inputs."""
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
EXPECTED = {"openscad-cad", "scad-modeler", "openscad-organic"}


def fail(message):
    raise SystemExit(f"distribution check failed: {message}")


meta = json.loads((ROOT / ".claude-plugin/plugin.json").read_text(encoding="utf-8"))
skills = {Path(p).name for p in meta.get("skills", [])}
if skills != EXPECTED:
    fail(f"plugin skill paths mismatch: {skills}")
for name in sorted(EXPECTED):
    skill = ROOT / name / "SKILL.md"
    if not skill.is_file():
        fail(f"missing {skill.relative_to(ROOT)}")
    content = skill.read_text(encoding="utf-8")
    match = re.search(r"(?m)^name:\s*([\w-]+)\s*$", content)
    if not match or match.group(1) != name:
        fail(f"invalid or mismatched frontmatter name in {skill.relative_to(ROOT)}")
organic = ROOT / "openscad-organic"
for rel in ("examples/hull_figure.scad", "examples/swept_limb.scad",
            "references/organic-patterns.scad", "references/miniature-tolerances.md",
            "tests/check_examples.py"):
    if not (organic / rel).is_file():
        fail(f"missing organic example asset {rel}")
incidents = json.loads((ROOT / "INCIDENTS.json").read_text(encoding="utf-8"))
if not isinstance(incidents, (dict, list)):
    fail("INCIDENTS.json must be a JSON object or array")
print("OK: plugin metadata, three skill manifests, organic examples, and shared log")
