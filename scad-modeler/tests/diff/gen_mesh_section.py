#!/usr/bin/env python3
"""Render the bore-feature fixtures and record pinned closed loops."""

import argparse
from pathlib import Path
import subprocess
import sys
import tempfile


SKILL = Path(__file__).resolve().parents[2]
OUTPUT = SKILL / "rust/crates/scad-mesh/tests/data/mesh_sections.tsv"
FIXTURES = {
    "features_axis_offset_fail": (3.0,),
    "features_coarse_fn_fail": (0.0, 3.0),
    "features_fine_fn_pass": (0.0, 3.0),
}


def area(points):
    return abs(sum(ax * by - ay * bx for (ax, ay, _), (bx, by, _) in zip(points, points[1:]))) / 2


def main():
    import trimesh

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    if trimesh.__version__ != "5.2.0":
        raise ValueError(f"pinned trimesh 5.2.0 required, found {trimesh.__version__}")
    got = subprocess.check_output(["openscad", "--version"], stderr=subprocess.STDOUT, text=True)
    if got.strip() != "OpenSCAD version 2026.10.11":
        raise ValueError(f"unexpected OpenSCAD version: {got.strip()}")

    rows = ["fixture\tz_mm\tclosed_loop_areas_mm2"]
    with tempfile.TemporaryDirectory(prefix="scad-sections-") as temp:
        for fixture, slices in FIXTURES.items():
            source = f"scad-modeler/tests/fixtures/{fixture}/part.scad"
            scad = Path(temp) / f"{fixture}.scad"
            scad.write_bytes(subprocess.check_output(
                ["git", "-C", str(SKILL.parent), "show", f"e42df09:{source}"],
            ))
            stl = scad.with_suffix(".stl")
            subprocess.run(["openscad", "-q", "-o", str(stl), str(scad)], check=True, timeout=120)
            mesh = trimesh.load(stl, force="mesh")
            for z in slices:
                result = mesh.section(plane_origin=[0, 0, z], plane_normal=[0, 0, 1])
                if result is None or len(result.discrete) < 2:
                    raise ValueError(f"{fixture}/{z}: expected a plate loop and a bore loop")
                loop_areas = ",".join(f"{value:.14g}" for value in sorted(map(area, result.discrete)))
                rows.append(f"{fixture}\t{z}\t{loop_areas}")
    data = "\n".join(rows) + "\n"
    if args.check:
        if OUTPUT.read_text(encoding="utf-8") != data:
            raise ValueError("section golden data differs")
    else:
        OUTPUT.write_text(data, encoding="utf-8")
    print(f"{len(rows) - 1} rendered plane sections")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"gen_mesh_section: {error}", file=sys.stderr)
        sys.exit(1)
