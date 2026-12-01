#!/usr/bin/env python3
"""Capture pinned trimesh metrics for the committed STL fixture inputs."""

import argparse
import json
from pathlib import Path
import subprocess
import sys

from gen_mesh_golden import fixture_stls


SKILL = Path(__file__).resolve().parents[2]
OUTPUT = SKILL / "rust/crates/scad-mesh/tests/data/mesh_metrics.tsv"


def main():
    import trimesh

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    if trimesh.__version__ != "5.2.0":
        raise ValueError(f"pinned trimesh 5.2.0 required, found {trimesh.__version__}")
    rows = ["path\teuler\tbodies\tsplit\twatertight\twinding\tvolume_ok\tbounds\tarea\tvolume"]
    for fixture in fixture_stls():
        mesh = trimesh.load(SKILL / fixture, force="mesh")
        bounds = mesh.bounds.tolist() if mesh.bounds is not None else None
        values = (str(fixture), mesh.euler_number, mesh.body_count,
                  len(mesh.split(only_watertight=False)), int(mesh.is_watertight),
                  int(mesh.is_winding_consistent), int(mesh.is_volume),
                  json.dumps(bounds, separators=(",", ":")), float(mesh.area), float(mesh.volume))
        rows.append("\t".join(map(str, values)))
    result = "\n".join(rows) + "\n"
    if args.check:
        if OUTPUT.read_text(encoding="utf-8") != result:
            raise ValueError("mesh metrics differ from the checked-in oracle data")
    else:
        OUTPUT.write_text(result, encoding="utf-8")
    print(f"{len(rows) - 1} pinned mesh metrics")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"gen_mesh_metrics: {error}", file=sys.stderr)
        sys.exit(1)
