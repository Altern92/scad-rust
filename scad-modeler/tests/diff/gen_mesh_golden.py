#!/usr/bin/env python3
"""Generate/check trimesh 5.2.0 post-process counts for every fixture STL."""
import argparse
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
OUTPUT = ROOT / "rust/crates/scad-mesh/tests/data/mesh_golden.tsv"
BASELINE = "e42df09"


def fixture_stls():
    tracked = subprocess.check_output(
        ["git", "-C", str(ROOT.parent), "ls-tree", "-r", "-z", "--name-only", BASELINE, "--",
         "scad-modeler/tests/fixtures"], text=True,
    ).split("\0")
    paths = sorted(pathlib.Path(path).relative_to("scad-modeler").as_posix()
                   for path in tracked if path.endswith(".stl"))
    unchanged = subprocess.run(
        ["git", "-C", str(ROOT), "diff", "--quiet", BASELINE, "--", *paths], check=False,
    )
    if not paths or unchanged.returncode != 0:
        raise ValueError(f"oracle STL inputs missing or differ from baseline {BASELINE}")
    return paths


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    try:
        import trimesh
    except ImportError as exc:
        raise SystemExit(f"pinned trimesh is required: {exc}")
    if trimesh.__version__ != "5.2.0":
        raise SystemExit(f"expected trimesh 5.2.0, found {trimesh.__version__}")
    paths = fixture_stls()
    rows = [f"# oracle_commit={BASELINE} trimesh=5.2.0 process=True fixtures={len(paths)}",
            "path\tvertices\tfaces"]
    for rel in paths:
        mesh = trimesh.load(ROOT / rel, force="mesh")
        rows.append(f"{rel}\t{len(mesh.vertices)}\t{len(mesh.faces)}")
    contents = "\n".join(rows) + "\n"
    if args.check:
        if not OUTPUT.exists() or OUTPUT.read_text(encoding="utf-8") != contents:
            print(f"stale golden data: regenerate with {pathlib.Path(__file__).relative_to(ROOT)}", file=sys.stderr)
            return 1
        print(f"{len(paths)} mesh fixture golden rows are fresh")
        return 0
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_text(contents, encoding="utf-8")
    print(f"wrote {len(paths)} mesh fixture golden rows to {OUTPUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
