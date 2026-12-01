#!/usr/bin/env python3
"""Generate/check trimesh 5.2.0 containment goldens and a non-watertight report."""

import argparse
from pathlib import Path
import subprocess
import sys

from gen_mesh_golden import fixture_stls


SKILL = Path(__file__).resolve().parents[2]
OUTPUT = SKILL / "rust/crates/scad-mesh/tests/data/mesh_contains.tsv"
REPORT = SKILL / "tests/diff/report/contains_non_watertight.tsv"
BASELINE = "e42df09"
COUNT = 10_000
MASK = (1 << 64) - 1
SEED = 0x5CAD


def points(bounds):
    state = SEED

    def value():
        nonlocal state
        state = (state + 0x9E3779B97F4A7C15) & MASK
        z = state
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & MASK
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK
        return ((z ^ (z >> 31)) >> 11) / (1 << 53)

    lower, upper = bounds
    extent = upper - lower
    return [[lower[i] + (value() * 1.25 - 0.125) * extent[i] for i in range(3)]
            for _ in range(COUNT)]


def main():
    import numpy as np
    import trimesh

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    if trimesh.__version__ != "5.2.0":
        raise SystemExit(f"pinned trimesh 5.2.0 required, got {trimesh.__version__}")

    rows = [f"# oracle_commit={BASELINE} trimesh=5.2.0 samples={COUNT}",
            "path\tcount\tinside_lsb_hex"]
    rejected = [f"# oracle_commit={BASELINE} trimesh=5.2.0 process=True",
                "path\tvertices\tfaces\teuler_number\twinding_consistent"]
    watertight_count = 0
    non_watertight_count = 0
    for fixture in fixture_stls():
        mesh = trimesh.load(SKILL / fixture, force="mesh")
        if not mesh.is_watertight:
            rejected.append(
                f"{fixture}\t{len(mesh.vertices)}\t{len(mesh.faces)}\t"
                f"{mesh.euler_number}\t{int(mesh.is_winding_consistent)}"
            )
            non_watertight_count += 1
            continue
        probes = np.asarray(points(mesh.bounds))
        inside = np.concatenate([mesh.contains(probes[i:i + 256])
                                 for i in range(0, COUNT, 256)])
        bitmap = np.packbits(inside, bitorder="little").tobytes().hex()
        rows.append(f"{fixture}\t{len(inside)}\t{bitmap}")
        print(f"{fixture}: {int(inside.sum())} inside of {len(inside)}", flush=True)
        watertight_count += 1

    contents = "\n".join(rows) + "\n"
    report = "\n".join(rejected) + "\n"
    if args.check:
        stale = []
        if not OUTPUT.exists() or OUTPUT.read_text(encoding="utf-8") != contents:
            stale.append(str(OUTPUT.relative_to(SKILL)))
        if not REPORT.exists() or REPORT.read_text(encoding="utf-8") != report:
            stale.append(str(REPORT.relative_to(SKILL)))
        if stale:
            print("stale containment artifacts: " + ", ".join(stale), file=sys.stderr)
            return 1
    else:
        OUTPUT.parent.mkdir(parents=True, exist_ok=True)
        REPORT.parent.mkdir(parents=True, exist_ok=True)
        OUTPUT.write_text(contents, encoding="utf-8")
        REPORT.write_text(report, encoding="utf-8")
    print(f"{watertight_count} watertight fixtures goldened; "
          f"{non_watertight_count} non-watertight fixtures reported")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
