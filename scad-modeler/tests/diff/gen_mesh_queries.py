#!/usr/bin/env python3
"""Generate/check pinned Trimesh/FCL goldens for scad-mesh spatial queries."""

import argparse
from pathlib import Path
import sys

import numpy as np
import trimesh
from gen_mesh_golden import fixture_stls

SKILL = Path(__file__).resolve().parents[2]
BASELINE = "e42df09"
MESH = "tests/fixtures/p27_strength/s2/blk_655.stl"
DISTANCE = SKILL / "rust/crates/scad-mesh/tests/data/mesh_distance.tsv"
CLOSEST = SKILL / "rust/crates/scad-mesh/tests/data/mesh_closest.tsv"
RAYS = SKILL / "rust/crates/scad-mesh/tests/data/mesh_rays.tsv"
OFFSETS_X = (18.0, 20.0, 20.25, 25.0, 100.0)
CLOSEST_POINTS = ((12.0, 0.0, -10.0), (0.0, 15.0, -10.0), (0.0, 0.0, -22.0))
RAY_INPUTS = (
    ((10.0, 10.0, 10.0), (0.0, 0.0, -1.0), 50.0),
    ((-30.0, 10.0, -10.0), (1.0, 0.0, 0.0), 50.0),
    ((30.0, 30.0, 10.0), (0.0, 0.0, -1.0), 50.0),
)


def close_rows(path: Path, text: str, check: bool) -> bool:
    if check:
        if not path.exists() or path.read_text(encoding="utf-8") != text:
            print(f"stale spatial golden: {path.relative_to(SKILL)}", file=sys.stderr)
            return False
    else:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
    return True


def main() -> int:
    import fcl

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    if trimesh.__version__ != "5.2.0":
        raise SystemExit(f"pinned trimesh 5.2.0 required, got {trimesh.__version__}")
    fcl_version = getattr(fcl, "__version__", None)
    if fcl_version != "0.7.0.11":
        raise SystemExit(f"pinned python-fcl 0.7.0.11 required, got {fcl_version}")
    if MESH not in fixture_stls():
        raise SystemExit(f"oracle mesh missing from pinned fixtures: {MESH}")
    mesh = trimesh.load(SKILL / MESH, force="mesh")

    distance_rows = [
        f"# oracle_commit={BASELINE} trimesh=5.2.0 python-fcl={fcl_version}",
        "scenario\tname_a\toffset_a\tname_b\toffset_b\tcolliding\tmin_distance",
    ]
    pair_cases = [(f"pair-{offset:g}", 0.0, "a", offset, "b")
                  for offset in OFFSETS_X]
    triad = {"a": 0.0, "b": 18.0, "c": 35.0}
    global_manager = trimesh.collision.CollisionManager()
    for name, offset in triad.items():
        transform = np.eye(4)
        transform[0, 3] = offset
        global_manager.add_object(name, mesh, transform=transform)
    global_collision, global_pairs = global_manager.in_collision_internal(return_names=True)
    if not global_collision:
        raise SystemExit("expected the triad to contain colliding pairs")
    collision_pairs = {tuple(sorted(pair)) for pair in global_pairs}
    for left, right in (("a", "b"), ("a", "c"), ("b", "c")):
        pair_cases.append(("triad", triad[left], left, triad[right], right,
                           tuple(sorted((left, right))) in collision_pairs))

    for case in pair_cases:
        if len(case) == 5:
            scenario, offset_a, name_a, offset_b, name_b = case
            expected_collision = None
        else:
            scenario, offset_a, name_a, offset_b, name_b, expected_collision = case
        ta = np.eye(4)
        tb = np.eye(4)
        ta[0, 3] = offset_a
        tb[0, 3] = offset_b
        first = trimesh.collision.CollisionManager()
        second = trimesh.collision.CollisionManager()
        first.add_object(name_a, mesh, transform=ta)
        second.add_object(name_b, mesh, transform=tb)
        colliding, pairs = first.in_collision_other(second, return_names=True)
        measured, names = first.min_distance_other(second, return_names=True)
        actual_pair = {tuple(sorted(pair)) for pair in pairs}
        if colliding != (actual_pair == {tuple(sorted((name_a, name_b)))}):
            raise SystemExit(f"collision pair set inconsistent for {case}")
        if expected_collision is not None and colliding != expected_collision:
            raise SystemExit(f"internal collision set inconsistent for {case}")
        if tuple(sorted(names)) != tuple(sorted((name_a, name_b))):
            raise SystemExit(f"minimum distance pair unexpected for {case}: {names}")
        distance_rows.append("\t".join((scenario, name_a, f"{offset_a:.9g}", name_b,
                                         f"{offset_b:.9g}", str(int(colliding)),
                                         f"{measured:.12g}")))

    closest_rows = [
        f"# oracle_commit={BASELINE} trimesh=5.2.0 process=True",
        "x\ty\tz\tclosest_x\tclosest_y\tclosest_z\tdistance",
    ]
    points = np.asarray(CLOSEST_POINTS)
    projected, distances, _ = trimesh.proximity.closest_point(mesh, points)
    for point, closest, distance in zip(points, projected, distances, strict=True):
        values = [*point, *closest, float(distance)]
        closest_rows.append("\t".join(f"{value:.12g}" for value in values))

    ray_rows = [
        f"# oracle_commit={BASELINE} trimesh=5.2.0 ray_triangle",
        "ox\toy\toz\tdx\tdy\tdz\tmax_distance\thit\tdistance\tx\ty\tz",
    ]
    intersector = trimesh.ray.ray_triangle.RayMeshIntersector(mesh)
    origins = np.asarray([item[0] for item in RAY_INPUTS])
    directions = np.asarray([item[1] for item in RAY_INPUTS])
    locations, ray_ids, _ = intersector.intersects_location(
        origins, directions, multiple_hits=False
    )
    by_ray = {int(index): point for point, index in zip(locations, ray_ids, strict=True)}
    for index, (origin, direction, maximum) in enumerate(RAY_INPUTS):
        hit = index in by_ray
        point = by_ray.get(index, (0.0, 0.0, 0.0))
        travel = float(np.linalg.norm(point - origin)) if hit else 0.0
        ray_rows.append("\t".join([
            *(f"{value:.12g}" for value in origin),
            *(f"{value:.12g}" for value in direction),
            f"{maximum:.12g}", str(int(hit)), f"{travel:.12g}",
            *(f"{value:.12g}" for value in point),
        ]))

    artifacts = (
        (DISTANCE, "\n".join(distance_rows) + "\n"),
        (CLOSEST, "\n".join(closest_rows) + "\n"),
        (RAYS, "\n".join(ray_rows) + "\n"),
    )
    ok = all(close_rows(path, text, args.check) for path, text in artifacts)
    if ok:
        print(f"checked/generated {len(pair_cases)} pair distances, "
              f"{len(CLOSEST_POINTS)} projections, {len(RAY_INPUTS)} rays")
        return 0
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
