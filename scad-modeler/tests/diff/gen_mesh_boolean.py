#!/usr/bin/env python3
"""Generate or verify manifold intersection volumes from pinned fixture meshes."""

import argparse
from importlib.metadata import version
from pathlib import Path

from gen_mesh_golden import fixture_stls

SKILL = Path(__file__).resolve().parents[2]
OUTPUT = SKILL / "rust/crates/scad-mesh/tests/data/mesh_boolean.tsv"
BLOCK = "tests/fixtures/p27_strength/s2"
ARM = "tests/fixtures/p27_motion/arm.stl"
CASES = (
    ("p27_overlap", f"{BLOCK}/blk_655.stl", f"{BLOCK}/blk_670.stl", 0),
    ("identical", ARM, ARM, 0),
    ("overlap", ARM, ARM, 20),
    ("face_contact", ARM, ARM, 40),
    ("separated", ARM, ARM, 50),
)


def main():
    import numpy as np
    import trimesh

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    if trimesh.__version__ != "5.2.0":
        raise SystemExit(f"expected trimesh 5.2.0, got {trimesh.__version__}")
    manifold_version = version("manifold3d")
    if manifold_version != "3.5.4":
        raise SystemExit(f"expected manifold3d 3.5.4, got {manifold_version}")
    fixtures = set(fixture_stls())
    rows = [f"# trimesh={trimesh.__version__} manifold3d={manifold_version}"]
    rows.append("name\tleft\tright\tshift_x\tvolume")
    for name, left, right, shift in CASES:
        if left not in fixtures or right not in fixtures:
            raise SystemExit(f"{name}: uses a fixture outside the pinned STL inventory")
        a, b = (trimesh.load(SKILL / path, force="mesh") for path in (left, right))
        b.apply_translation([shift, 0, 0])
        mesh = trimesh.boolean.intersection([a, b], engine="manifold")
        with np.errstate(invalid="ignore"):
            volume = mesh.volume if len(mesh.faces) else 0.0
        rows.append(f"{name}\t{left}\t{right}\t{shift}\t{volume:.15g}")
    contents = "\n".join(rows) + "\n"
    if args.check:
        if OUTPUT.read_text(encoding="utf-8") != contents:
            raise SystemExit(f"stale golden data: {OUTPUT}")
    else:
        OUTPUT.write_text(contents, encoding="utf-8")
    print(f"{len(CASES)} pinned Boolean intersection volumes")


if __name__ == "__main__":
    main()
