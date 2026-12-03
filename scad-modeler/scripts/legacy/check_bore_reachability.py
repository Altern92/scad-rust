#!/usr/bin/env python3
"""Verify a bore/pocket is actually open to the outside of the part, not sealed.

`check_features.py` measures a bore's diameter wherever it's told to probe.
`check_connectivity.py` and `is_watertight` both report clean for a fully
enclosed internal cavity. None of them can tell a real through-bore from a
sealed tunnel, because a sealed cavity is still one connected, perfectly
valid watertight shell -- geometrically indistinguishable from a good bore
by any check that doesn't know where "outside the part" is.

Confirmed failure mode, not a hypothetical: a gearbox frame with three
bearing towers built as cylinders with a bore drilled perpendicular through
each tower's own center axis passed every check above while all three bores
were sealed behind ~8mm of solid, un-bored material -- a wall centered
exactly on the tower's own axis, so reaching the tower's true (curved)
exterior needed the tower's full radius, not the small fixed buffer the
bore actually had. The part was completely unassemblable and nothing said
so (INCIDENTS.md, 2026-08-19, "bearing bores never reached the tower's
true exterior surface").

This does a point-containment scan along each declared bore's own axis,
from a point outside the part to the bore's seat position, and fails if any
sampled point along that path is inside the solid mesh. A declared
"diameter" also checks a 3D gauge over that entire segment, catching features
that lie between the centreline and perimeter rays.

Declare each bore to check in a JSON file passed with --bores:

    [
      {"name": "bearing_tower_1_bore", "part": "gearbox_frame",
       "start": [-50, 10, 10], "end": [4, 10, 10], "step_mm": 0.5}
    ]

"start" is a point that must be OUTSIDE the part, on the bore's centerline,
beyond where the bore enters. "end" is the seat position (how far in the
bearing/shaft/fastener actually needs to travel) -- not necessarily the
part's far surface. "part" is matched case-insensitively as a substring
against each input STL's basename, the same convention check_collisions.py
uses for its contacts file. "step_mm" defaults to 0.25mm if omitted.

Getting start/end backwards or wrong doesn't fail closed -- a bore checked
against the wrong axis or a start point that's already inside the part
will pass regardless of whether the real bore is open. This checks exactly
the segment it's told to check; it is not a substitute for looking at the
part.

Requires: trimesh, numpy, rtree (trimesh's point-in-mesh containment test needs
rtree for its triangle bounds tree; without it `.contains()` raises
ModuleNotFoundError, not a silent wrong answer -- confirmed by hitting this
directly while building this script). Install with:
    pip install trimesh numpy rtree

Usage:
    python3 check_bore_reachability.py --bores bores.json build/*.stl

Exit codes:
    0  pass -- every declared bore's path is clear along its whole segment.
    3  fail -- at least one declared bore is blocked by solid material.
    4  usage/runtime error (missing file, no matching part, bad declaration).
    5  inconclusive (the specified 3D gauge could not be measured).
"""
import argparse
import json
import math
import os
import sys

EXIT_OK = 0
EXIT_FAIL = 3
EXIT_USAGE = 4
EXIT_INCONCLUSIVE = 5

try:
    import numpy as np
    import trimesh
except ImportError:
    __import__("mesh_python").reexec()
    print("ERROR: trimesh/numpy not installed. Run: bash scripts/setup_env.sh",
          file=sys.stderr)
    sys.exit(EXIT_USAGE)

try:
    import rtree  # noqa: F401  -- trimesh.contains() needs this, checked eagerly
except ImportError:
    print("ERROR: rtree not installed -- trimesh's point-in-mesh containment test "
          "needs it for its triangle bounds tree. Run: pip install rtree",
          file=sys.stderr)
    sys.exit(EXIT_USAGE)


def load_bores(path):
    try:
        with open(path, "r", encoding="utf-8") as f:
            data = json.load(f)
    except (OSError, ValueError) as e:
        print(f"ERROR: cannot read bores file {path}: {e}", file=sys.stderr)
        sys.exit(EXIT_USAGE)
    if isinstance(data, dict):
        data = data.get("bores", [])
    if not isinstance(data, list):
        print(f"ERROR: {path} must contain a JSON list of bore entries, or an "
              f"object with a \"bores\" list.", file=sys.stderr)
        sys.exit(EXIT_USAGE)
    for entry in data:
        missing = [k for k in ("name", "part", "start", "end") if k not in entry]
        if missing:
            print(f"ERROR: bore entry missing {missing}: {entry}", file=sys.stderr)
            sys.exit(EXIT_USAGE)
        if len(entry["start"]) != 3 or len(entry["end"]) != 3:
            print(f"ERROR: bore '{entry.get('name')}' start/end must be [x,y,z]: "
                  f"{entry}", file=sys.stderr)
            sys.exit(EXIT_USAGE)
    return data


def match_part(bores, stl_path):
    base = os.path.splitext(os.path.basename(stl_path))[0].lower()
    return [b for b in bores if str(b["part"]).lower() == base]  # P26 / AC-3b: exact names


def sample_axis(start, end, step_mm):
    start = np.array(start, dtype=float)
    end = np.array(end, dtype=float)
    length = float(np.linalg.norm(end - start))
    if length == 0.0:
        return np.array([start])
    n = max(2, int(length / step_mm) + 1)
    return np.linspace(start, end, n)


def ray_hits(m, origins, d, length):
    """Does any ray from origins along unit d hit the surface before length? (audit A6: sampling every step_mm
    stepped over a 0.2 mm skin; a ray has no gap)."""
    locs, idx, _ = m.ray.intersects_location(origins, np.tile(d, (len(origins), 1)), multiple_hits=False)
    return bool(len(idx)) and bool((np.linalg.norm(locs - origins[idx], axis=1) < length).any())


def ring(start, d, radius, n=16):
    a = np.cross(d, [1.0, 0, 0] if abs(d[0]) < 0.9 else [0, 1.0, 0]); a /= np.linalg.norm(a)
    b = np.cross(d, a)
    return np.array([start + radius * (math.cos(t) * a + math.sin(t) * b) for t in np.linspace(0, 2 * math.pi, n, endpoint=False)])


def seat_diameter(m, axis_pts, d, n=72):
    """Audit A6: the bore's across-flats at the seat, from radial rays to the hole wall, for an entry without
    "diameter". Walks back from `end` to the first axis point fully enclosed by material (a through bore's `end`
    may sit outside the part). shortcut: an obstruction AT the seat shrinks the inferred size; declare
    "diameter" when that matters."""
    dirs = ring(np.zeros(3), d, 1.0, n)
    for p in axis_pts[::-1]:
        locs, idx, _ = m.ray.intersects_location(np.tile(p, (n, 1)), dirs, multiple_hits=False)
        if len(set(idx.tolist())) == n:
            # x cos(pi/n): a ray between two wall facets' normals overshoots the inradius by at most 1/cos(pi/n)
            return 2.0 * float(np.linalg.norm(locs - p, axis=1).min()) * math.cos(math.pi / n)
    return None


def faceted_bore_profile(mesh, start, end, diameter):
    """Recognize a centered, nominal regular facet loop for the full-depth gauge."""
    try:
        from shapely.geometry import Point, Polygon
    except ImportError:
        return None

    direction = end - start
    direction /= np.linalg.norm(direction)
    basis = ring(np.zeros(3), direction, 1.0, n=4)[:2]
    radius = diameter / 2
    # STL coordinates can round at an edge; the 0.01 mm gauge allowance
    # remains separate from this regular-polygon recognition tolerance.
    tolerance = max(1e-5, radius * 1e-5)
    origin = Point(0, 0)
    for fraction in (0.5, 0.25, 0.75):
        centre = start + fraction * (end - start)
        section = mesh.section(plane_origin=centre, plane_normal=direction)
        if section is None:
            continue
        loops = [Polygon((loop - centre) @ basis.T) for loop in section.discrete if len(loop) >= 4]
        enclosing = sorted((loop for loop in loops if loop.is_valid and loop.contains(origin)),
                           key=lambda loop: loop.area)
        if len(enclosing) % 2:
            continue  # the axis is in material or outside a closed cavity
        if not enclosing:
            continue
        vertices = np.asarray(enclosing[0].simplify(tolerance, preserve_topology=True).exterior.coords)[:-1]
        if len(vertices) < 16 or not np.allclose(np.linalg.norm(vertices, axis=1), radius, rtol=0, atol=tolerance):
            continue
        angles = np.sort(np.arctan2(vertices[:, 1], vertices[:, 0]))
        gaps = np.diff(np.r_[angles, angles[0] + 2 * math.pi])
        if np.allclose(gaps, 2 * math.pi / len(vertices), rtol=0, atol=tolerance / radius):
            return vertices @ basis
    return None


def gauge_overlap(mesh, start, end, diameter, radial_allowance=0.01, profile=None):
    """Volume of material within the nominal gauge or a verified matching facet profile."""
    if profile is None:
        gauge = trimesh.creation.cylinder(radius=diameter / 2 - radial_allowance,
                                          segment=np.array([start, end]), sections=96)
    else:
        inset = profile * (1 - 2 * radial_allowance / diameter)
        gauge = trimesh.convex.convex_hull(np.vstack([inset + start, inset + end]))
    overlap = trimesh.boolean.intersection([mesh, gauge], engine="manifold")
    return 0.0 if overlap.is_empty else abs(float(overlap.volume))


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                      formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("stls", nargs="*", help="positioned part STLs")
    parser.add_argument("--bores", required=True,
                         help="JSON file declaring bore axis segments to check")
    args = parser.parse_args()

    if not args.stls:
        print("Need at least 1 STL file to check.", file=sys.stderr)
        return EXIT_USAGE

    bores = load_bores(args.bores)
    if not bores:
        print(f"ERROR: {args.bores} declares no bores.", file=sys.stderr)
        return EXIT_USAGE

    failures = []
    checked = 0
    matched_names = set()

    for stl_path in args.stls:
        entries = match_part(bores, stl_path)
        if not entries:
            continue
        try:
            m = trimesh.load(stl_path, force="mesh")
        except Exception as e:
            print(f"ERROR: cannot load {stl_path}: {e}", file=sys.stderr)
            return EXIT_USAGE
        if m.is_empty:
            print(f"ERROR: {stl_path} contains no geometry.", file=sys.stderr)
            return EXIT_USAGE
        if not m.is_watertight:
            print(f"ERROR: {stl_path} is not watertight -- containment results "
                  f"for it are unreliable.", file=sys.stderr)
            return EXIT_USAGE

        for entry in entries:
            matched_names.add(entry["name"])
            step = float(entry.get("step_mm", 0.25))
            axis_pts = sample_axis(entry["start"], entry["end"], step)
            inside = m.contains(axis_pts)
            blocked = axis_pts[inside]
            checked += 1
            s0, e0 = np.array(entry["start"], float), np.array(entry["end"], float)
            length = float(np.linalg.norm(e0 - s0))
            dvec = (e0 - s0) / length if length else np.array([0, 0, 1.0])
            if not len(blocked) and length and ray_hits(m, s0[None, :], dvec, length):
                hit = m.ray.intersects_location(s0[None, :], dvec[None, :], multiple_hits=False)[0][0]
                blocked = hit[None, :]
            dia = entry.get("diameter")
            declared_diameter = dia is not None
            if declared_diameter:
                if isinstance(dia, bool) or not isinstance(dia, (int, float)) or not math.isfinite(dia) or dia <= 0.02 or not length:
                    print(f"ERROR: bore '{entry['name']}' needs a finite diameter above 0.02 mm and different endpoints",
                          file=sys.stderr)
                    return EXIT_USAGE
            if dia is None and not len(blocked) and length:
                dia = seat_diameter(m, axis_pts, dvec)
                if dia is None:
                    failures.append(f"UNDECLARED: '{entry['name']}' in {os.path.basename(stl_path)} has no \"diameter\" and "
                                    f"no closed hole wall was found near its seat to infer one -- only a centreline "
                                    f"would be checked, and a pinhole passes that")
                    continue
                print(f"NOTE: '{entry['name']}' has no \"diameter\" -- inferred {dia:.2f} mm from the hole wall at the seat "
                      f"and checked that width along the path; declare \"diameter\" for the size the part really needs")
            profile = None
            if dia is not None and not len(blocked) and length and ray_hits(m, ring(s0, dvec, float(dia) / 2 - 0.01), dvec, length):
                if declared_diameter:
                    profile = faceted_bore_profile(m, s0, e0, float(dia))
                if profile is None:
                    kind = "declared" if declared_diameter else "seat (inferred)"
                    failures.append(f"BLOCKED: '{entry['name']}' in {os.path.basename(stl_path)} -- narrower than the {kind} "
                                    f"diameter {dia:g}: a ray at radius {float(dia) / 2:g} mm from the axis hits material before the seat")
                    continue
            if declared_diameter and not len(blocked):
                try:
                    volume = gauge_overlap(m, s0, e0, float(dia), profile=profile)
                    if volume > 1e-6 and profile is None:
                        profile = faceted_bore_profile(m, s0, e0, float(dia))
                        if profile is not None:
                            volume = gauge_overlap(m, s0, e0, float(dia), profile=profile)
                except (ImportError, ValueError, RuntimeError) as exc:
                    print(f"INCONCLUSIVE: could not measure the 3D gauge for '{entry['name']}': {exc}", file=sys.stderr)
                    return EXIT_INCONCLUSIVE
                if not math.isfinite(volume):
                    print(f"INCONCLUSIVE: non-finite 3D gauge volume for '{entry['name']}'", file=sys.stderr)
                    return EXIT_INCONCLUSIVE
                if volume > 1e-6:
                    failures.append(f"BLOCKED: '{entry['name']}' in {os.path.basename(stl_path)} -- "
                                    f"3D gauge of diameter {dia:g} mm intersects {volume:.6g} mm? of material")
                    continue
            if len(blocked) > 0:
                first = blocked[0]
                failures.append(
                    f"BLOCKED: '{entry['name']}' in {os.path.basename(stl_path)} -- "
                    f"{len(blocked)}/{len(axis_pts)} sampled points along the bore "
                    f"axis are inside solid material, first at "
                    f"({first[0]:.2f}, {first[1]:.2f}, {first[2]:.2f})")

    unmatched = {b["name"] for b in bores} - matched_names
    if unmatched:
        print(f"ERROR: no input STL matched these declared bores' \"part\": "
              f"{sorted(unmatched)}", file=sys.stderr)
        return EXIT_USAGE

    if failures:
        print("FAIL:")
        for f in failures:
            print(f"  - {f} -- Hint: " + ("add \"diameter\" (the size of what goes in) to this entry in bores.json"
                  if f.startswith("UNDECLARED") else "extend the bore/pocket geometry in the part's .scad so material "
                  "is removed along the whole declared path (or correct the bore's start/end in bores.json)"))
        print("Fix at the source -- extend the bore/pocket geometry so material "
              "is actually removed along the whole declared path. Do not shorten "
              "the declared 'end' just to make this pass; 'end' is the real seat "
              "position the bearing/shaft/fastener needs to reach.")
        return EXIT_FAIL

    print(f"OK: {checked} declared bore(s) clear along their full path.")
    return EXIT_OK


if __name__ == "__main__":
    _exit = main()
    try:
        from validation_log import log_run, label_for_exit
        log_run("bore_reachability", _exit, "check_bore_reachability.py " + " ".join(sys.argv[1:]), label_for_exit(_exit))
    except Exception:
        pass
    sys.exit(_exit)
