#!/usr/bin/env python3
"""Declared relations between positioned parts: coaxial, coplanar, parallel, perpendicular, symmetric (P49b, 2026-11-29).

Each part can pass its own checks and still sit wrong: a lid 0.3 mm proud of its frame, a bracket a few degrees
off square, a left/right pair that is a copy instead of a mirror. Nothing else compares two parts' geometry.

relations.json {"relations": [{"type", "parts": [A, B], ...}]}, parts = names of build/positioned/<name>.stl.
  coplanar       "normals": [nA, nB] (required); same plane: angle <= angle_deg, offset <= tol_mm
  parallel       "normals": optional; angle between the face normals <= angle_deg
  perpendicular  "normals": optional; |90 - angle| <= angle_deg
  coaxial        "axis": [x,y,z] (required, nominal direction), "near": [x,y,z] (optional);
                 angle between the axes <= angle_deg, offset of each axis from the other <= offset_mm
  symmetric      "plane": {"point", "normal"} (required); B vs A mirrored about the plane: the largest distance of
                 1000 surface samples of each mesh from the other <= tol_mm
Defaults: angle_deg 0.5, tol_mm / offset_mm 0.05.

Selection (anything that does not pick exactly one feature is a usage error, never a guess):
  face, normal given: the flat face (trimesh facet) within 15 deg of the normal lying furthest along it (a lid
    top, not the pocket floor under it); a second non-parallel face within 0.01 mm of it = ambiguous.
  face, no normal (or null): the largest flat face; a non-parallel face within 1 % of its area = ambiguous.
  cylinder: faces whose normals are within 15 deg of perpendicular to "axis", split into connected rings; a ring
    whose >= 12 vertices lie on one circle (rms < 1 % of r) is a cylinder; its axis is fitted from the face normals
    (so a tilted bore is measured, not assumed). More than one cylinder needs "near": the one with a vertex closest
    to it. A stepped peg is two cylinders.
shortcut: a ring with extra CSG vertices mid-chord on a coarse $fn (< 32) may not count as a cylinder; add "near"
or raise $fn.

Usage: python3 check_relations.py --project-dir . [--relations relations.json]
Exit: 0 pass, 2 nothing to check, 3 fail, 4 usage.
"""
import argparse
import json
import os
import sys

EXIT_OK, EXIT_NONE, EXIT_FAIL, EXIT_USAGE = 0, 2, 3, 4
SEL_DEG = 15.0   # selection cone: wide enough to find a face that is a few degrees off, so it FAILs instead
TIE_MM, TIE_AREA, PAR_DEG = 0.01, 0.99, 0.5

try:
    import numpy as np
    import trimesh
except ImportError:
    __import__("mesh_python").reexec()
    print("ERROR: trimesh not installed. Run: bash scripts/setup_env.sh", file=sys.stderr)
    sys.exit(EXIT_USAGE)


class Usage(Exception):
    pass


def unit(v, what):
    try:
        v = np.array(v, float).reshape(3)
    except (TypeError, ValueError):
        raise Usage(f"{what} must be [x, y, z]")
    if np.linalg.norm(v) < 1e-9:
        raise Usage(f"{what} is a zero vector")
    return v / np.linalg.norm(v)


def angle(a, b):
    """Angle between two lines (direction sign ignored), degrees in [0, 90]."""
    return float(np.degrees(np.arccos(min(1.0, abs(float(np.dot(a, b)))))))


def face(m, name, normal):
    """(unit normal, centroid) of the selected flat face."""
    ids = m.facets
    if not ids:
        raise Usage(f"{name}: no flat face")
    area = np.array(m.facets_area)
    nrm = np.array(m.facets_normal)
    cen = np.array([np.average(m.triangles_center[f], axis=0, weights=m.area_faces[f]) for f in ids])
    if normal is None:
        i = int(np.argmax(area))
        rivals = [j for j in range(len(ids)) if j != i and area[j] >= TIE_AREA * area[i]]
        what = "largest flat face"
    else:
        n = unit(normal, f"{name}: normal")
        cand = [j for j in range(len(ids)) if np.degrees(np.arccos(np.clip(nrm[j] @ n, -1, 1))) <= SEL_DEG]
        if not cand:
            raise Usage(f"{name}: no flat face within {SEL_DEG:g} deg of normal {list(normal)}")
        i = max(cand, key=lambda j: cen[j] @ n)
        rivals = [j for j in cand if j != i and cen[j] @ n >= cen[i] @ n - TIE_MM]
        what = f"outermost face along {list(normal)}"
    if any(angle(nrm[j], nrm[i]) > PAR_DEG for j in rivals):
        raise Usage(f"{name}: {what} is ambiguous (two non-parallel faces tie) -- pick it with a normal")
    return nrm[i], cen[i]


def cylinder(m, name, axis, near):
    """(unit axis, point on the axis at the feature) of the one selected cylindrical face."""
    d = unit(axis, "axis")
    sel = np.nonzero(np.abs(m.face_normals @ d) < np.sin(np.radians(SEL_DEG)))[0]
    keep = set(sel.tolist())
    edges = [e for e in m.face_adjacency if e[0] in keep and e[1] in keep]
    found = []
    for comp in trimesh.graph.connected_components(edges, nodes=sel):
        n, w = m.face_normals[comp], m.area_faces[comp]
        a = np.linalg.eigh((n * w[:, None]).T @ n)[1][:, 0]   # the direction every side normal is perpendicular to
        a = a if a @ d > 0 else -a
        pts = m.vertices[np.unique(m.faces[comp])]
        u = np.cross(a, [1.0, 0, 0] if abs(a[0]) < 0.9 else [0, 1.0, 0])
        u /= np.linalg.norm(u)
        v = np.cross(a, u)
        xy = np.c_[pts @ u, pts @ v]
        if len(np.unique(np.round(xy, 3), axis=0)) < 12:
            continue
        sol = np.linalg.lstsq(np.c_[2 * xy, np.ones(len(xy))], (xy ** 2).sum(1), rcond=None)[0]
        r = np.sqrt(sol[2] + sol[0] ** 2 + sol[1] ** 2)
        if np.sqrt(np.mean((np.linalg.norm(xy - sol[:2], axis=1) - r) ** 2)) > 0.01 * r:
            continue
        found.append((a, sol[0] * u + sol[1] * v + np.mean(pts @ a) * a, pts))
    if not found:
        raise Usage(f"{name}: no cylindrical face around axis {list(axis)}")
    if len(found) > 1:
        if near is None:
            raise Usage(f"{name}: {len(found)} cylindrical faces around axis {list(axis)} -- add \"near\": [x, y, z]")
        p = np.array(near, float)
        dist = sorted((float(np.min(np.linalg.norm(f[2] - p, axis=1))), k) for k, f in enumerate(found))
        if dist[1][0] - dist[0][0] < TIE_MM:
            raise Usage(f"{name}: two cylindrical faces equally near {list(near)}")
        found = [found[dist[0][1]]]
    return found[0][0], found[0][1]


def off_line(p, c, a):
    """Distance of point p from the line through c along a."""
    return float(np.linalg.norm(np.cross(p - c, a)))


def check(rel, mesh):
    typ = rel.get("type")
    parts = rel.get("parts")
    if not (isinstance(parts, list) and len(parts) == 2):
        raise Usage(f"{typ}: parts must name two positioned parts")
    ma, mb = mesh(parts[0]), mesh(parts[1])
    tag = f"{typ} {parts[0]} ~ {parts[1]}"
    adeg = float(rel.get("angle_deg", 0.5))
    if typ in ("coplanar", "parallel", "perpendicular"):
        ns = rel.get("normals", [None, None])
        if typ == "coplanar" and (not isinstance(ns, list) or None in ns):
            raise Usage(f"{tag}: coplanar needs \"normals\": [nA, nB] (which face of each part)")
        if not (isinstance(ns, list) and len(ns) == 2):
            raise Usage(f"{tag}: normals must be [nA, nB] (null = largest face)")
        (na, ca), (nb, cb) = face(ma, parts[0], ns[0]), face(mb, parts[1], ns[1])
        ang = angle(na, nb)
        if typ == "coplanar":
            tol = float(rel.get("tol_mm", 0.05))
            off = max(abs(float((cb - ca) @ na)), abs(float((ca - cb) @ nb)))
            head = f"angle {ang:.2f} deg, offset {off:.3f} mm (tol {adeg:g} deg, {tol:g} mm)"
            out = []
            if ang > adeg:
                out.append(f"faces {ang:.2f} deg apart > {adeg:g} -- Hint: one part is tilted; fix its rotate() in assembly.scad")
            if off > tol:
                out.append(f"offset {off:.3f} > {tol:g} mm -- the faces are not flush -- Hint: move {parts[1]} "
                           f"{off:.3f} mm along the normal or change the seat depth (pocket, lid thickness) so they meet")
            return tag, head, out
        dev = ang if typ == "parallel" else 90.0 - ang
        head = f"angle {ang:.2f} deg (tol {adeg:g} deg)"
        if dev > adeg:
            return tag, head, [f"{dev:.2f} deg off {typ} -- Hint: square the part's rotate() in assembly.scad, or pick "
                               "the intended faces with \"normals\" if the largest face is the wrong one"]
        return tag, head, []
    if typ == "coaxial":
        if "axis" not in rel:
            raise Usage(f"{tag}: coaxial needs \"axis\": [x, y, z] (nominal direction of the bore/peg)")
        near = rel.get("near")
        (aa, pa), (ab, pb) = cylinder(ma, parts[0], rel["axis"], near), cylinder(mb, parts[1], rel["axis"], near)
        tol = float(rel.get("offset_mm", 0.05))
        ang = angle(aa, ab)
        off = max(off_line(pb, pa, aa), off_line(pa, pb, ab))
        head = f"angle {ang:.2f} deg, offset {off:.3f} mm (tol {adeg:g} deg, {tol:g} mm)"
        out = []
        if ang > adeg:
            out.append(f"axes {ang:.2f} deg apart > {adeg:g} -- Hint: the bore or peg is tilted; fix its rotate()")
        if off > tol:
            out.append(f"axes {off:.3f} mm apart > {tol:g} -- Hint: move {parts[1]} onto the axis of {parts[0]} "
                       "(same translate() source for both, e.g. one shared position in params.scad)")
        return tag, head, out
    if typ == "symmetric":
        pl = rel.get("plane")
        if not isinstance(pl, dict) or "point" not in pl or "normal" not in pl:
            raise Usage(f"{tag}: symmetric needs \"plane\": {{\"point\": [x,y,z], \"normal\": [x,y,z]}}")
        n, p = unit(pl["normal"], "plane normal"), np.array(pl["point"], float)
        mir = ma.copy()
        mir.vertices = mir.vertices - 2 * np.outer((mir.vertices - p) @ n, n)
        tol = float(rel.get("tol_mm", 0.05))
        dev = 0.0
        for x, y in ((mir, mb), (mb, mir)):
            pts = trimesh.sample.sample_surface(x, 1000, seed=0)[0]
            dev = max(dev, float(trimesh.proximity.closest_point(y, pts)[1].max()))
        head = f"deviation {dev:.3f} mm (tol {tol:g} mm)"
        if dev > tol:
            return tag, head, [f"{parts[1]} is not {parts[0]} mirrored (worst point {dev:.3f} mm off) -- Hint: make "
                               f"{parts[1]} with mirror() of {parts[0]} about the declared plane, not a copy or a "
                               "translate()"]
        return tag, head, []
    raise Usage(f"unknown relation type {typ!r} (coaxial, coplanar, parallel, perpendicular, symmetric)")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--project-dir", default=".")
    ap.add_argument("--relations", default="relations.json")
    a = ap.parse_args()
    p = os.path.join(a.project_dir, a.relations)
    if not os.path.isfile(p):
        print("SKIP relations: no relations.json (no relation between parts declared)")
        return EXIT_NONE
    try:
        rels = json.load(open(p)).get("relations", [])
    except (ValueError, AttributeError) as e:
        print(f"ERROR: {p}: {e}", file=sys.stderr)
        return EXIT_USAGE
    if not rels:
        print("SKIP relations: relations.json declares no relations")
        return EXIT_NONE
    pos = os.path.join(a.project_dir, "build", "positioned")
    meshes = {}

    def mesh(n):
        f = os.path.join(pos, f"{n}.stl")
        if not os.path.isfile(f):
            raise Usage(f"no positioned part {n!r} ({f}; run validate_scad.sh --all)")
        if n not in meshes:
            meshes[n] = trimesh.load(f, force="mesh")
        return meshes[n]

    fails = 0
    for rel in rels:
        try:
            tag, head, out = check(rel, mesh)
        except Usage as e:
            print(f"ERROR: {p}: {e}", file=sys.stderr)
            return EXIT_USAGE
        except (AttributeError, KeyError, TypeError, ValueError) as e:
            print(f"ERROR: {p}: relation {rel}: bad field ({e})", file=sys.stderr)
            return EXIT_USAGE
        print(f"{'FAIL' if out else 'OK  '} {tag}: {head}")
        for o in out:
            print(f"       {o}")
        fails += bool(out)
    print(f"RELATIONS: {len(rels)} relation(s), {fails} failure(s)")
    return EXIT_FAIL if fails else EXIT_OK


if __name__ == "__main__":
    sys.exit(main())
