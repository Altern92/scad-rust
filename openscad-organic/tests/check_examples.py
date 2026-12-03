"""Render the two organic examples, then exercise their negative controls."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

import trimesh

SKILL = Path(__file__).resolve().parents[1]
PROPORTIONS = SKILL.parent / "scad-modeler/scripts/check_proportions.py"
OPENSCAD = os.environ.get("OPENSCAD", "openscad")


def render(source, dest, *defines):
    subprocess.run([OPENSCAD, "--backend=Manifold", "--export-format", "binstl",
                    *defines, "-o", str(dest), str(source)], capture_output=True, check=True, timeout=100)
    mesh = trimesh.load(dest, force="mesh")
    if not mesh.is_watertight or mesh.body_count != 1:
        raise AssertionError(f"{source.name}: expected one watertight solid")


with tempfile.TemporaryDirectory() as work:
    root = Path(work)
    for name, define in (("hull_figure", "HEAD_Z=15"), ("swept_limb", "D1=10")):
        source = SKILL / "examples" / (name + ".scad")
        for expect, flags in ((0, ()), (3, ("-D", define))):
            dest = root / (name + ".stl")
            render(source, dest, *flags)
            result = subprocess.run([sys.executable, str(PROPORTIONS), "--scad", str(source), "--stl", str(dest)],
                                    capture_output=True, text=True)
            print(name, flags or "positive control", result.stdout.strip())
            if result.returncode != expect:
                raise AssertionError(f"expected exit {expect}, got {result.returncode}: {result.stderr}")

    snap = root / "snap.scad"
    snap.write_text(f"use <{(SKILL / 'references/organic-patterns.scad').as_posix()}>\nsnap_base();\n",
                    encoding="utf-8")
    render(snap, root / "snap.stl")
    print("PASS: snap base is one watertight solid")
