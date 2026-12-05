#!/usr/bin/env python3
"""Independent STL facts for bench/external (stdlib only, shares no code with scad-check).

Usage: python3 -I mesh_facts.py FILE.stl [--weld EPS]
Prints one line: bbox=dx,dy,dz faces=N boundary_edges=N nonmanifold_edges=N
misoriented_edges=N degenerate_faces=N closed=0|1 oriented=0|1.

Vertices are welded by exact coordinates (as Thingi10K's metadata does), or, with --weld EPS,
snapped to a grid of EPS mm. An edge is boundary when one face uses it, non-manifold when more
than two do, and misoriented when its two faces traverse it in the same direction.
"""
import struct
import sys
from collections import Counter


def triangles(path):
    data = open(path, "rb").read()
    if len(data) >= 84:
        n = struct.unpack_from("<I", data, 80)[0]
        if 84 + 50 * n == len(data):
            for i in range(n):
                v = struct.unpack_from("<12f", data, 84 + 50 * i)
                yield (v[3:6], v[6:9], v[9:12])
            return
    verts = []
    for line in data.decode("latin-1").splitlines():
        parts = line.split()
        if parts[:1] == ["vertex"]:
            verts.append(tuple(float(x) for x in parts[1:4]))
            if len(verts) == 3:
                yield tuple(verts)
                verts = []


def facts(path, weld=0.0):
    key = (lambda p: tuple(round(c / weld) for c in p)) if weld else tuple
    ids, faces, lo, hi = {}, [], [float("inf")] * 3, [float("-inf")] * 3
    for tri in triangles(path):
        face = []
        for p in tri:
            lo = [min(a, b) for a, b in zip(lo, p)]
            hi = [max(a, b) for a, b in zip(hi, p)]
            face.append(ids.setdefault(key(p), len(ids)))
        faces.append((face, tri))
    directed, undirected, degenerate = Counter(), Counter(), 0
    for face, tri in faces:
        a, b, c = tri
        u = [b[i] - a[i] for i in range(3)]
        w = [c[i] - a[i] for i in range(3)]
        cross = (u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0])
        if len(set(face)) < 3 or cross == (0.0, 0.0, 0.0):
            degenerate += 1
        for s, e in ((face[0], face[1]), (face[1], face[2]), (face[2], face[0])):
            if s != e:
                directed[(s, e)] += 1
                undirected[(min(s, e), max(s, e))] += 1
    boundary = sum(1 for n in undirected.values() if n == 1)
    nonmanifold = sum(1 for n in undirected.values() if n > 2)
    misoriented = sum(1 for (s, e), n in undirected.items() if n == 2 and directed[(s, e)] != 1)
    dims = ",".join(f"{h - l:.6g}" for l, h in zip(lo, hi))
    return (f"bbox={dims} faces={len(faces)} boundary_edges={boundary} nonmanifold_edges={nonmanifold} "
            f"misoriented_edges={misoriented} degenerate_faces={degenerate} "
            f"closed={int(boundary == 0 and nonmanifold == 0)} oriented={int(misoriented == 0)}")


if __name__ == "__main__":
    args = sys.argv[1:]
    weld = 0.0
    if "--weld" in args:
        i = args.index("--weld")
        weld = float(args[i + 1])
        del args[i:i + 2]
    if len(args) != 1:
        sys.exit("usage: mesh_facts.py FILE.stl [--weld EPS]")
    print(facts(args[0], weld))
