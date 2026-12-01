#!/usr/bin/env python3
"""Render small cylinders and record observed OpenSCAD ring vertex counts."""
import argparse
import importlib.util
import pathlib
import shutil
import struct
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]


def binary_stl_vertices(path):
    data = path.read_bytes()
    if len(data) < 84:
        raise ValueError("short STL")
    count = struct.unpack_from("<I", data, 80)[0]
    if len(data) != 84 + 50 * count:
        points = set()
        for raw in data.decode("ascii").splitlines():
            fields = raw.strip().split()
            if len(fields) == 4 and fields[0] == "vertex":
                x, y, z = map(float, fields[1:])
                if abs(z) < 1e-6:
                    points.add((round(x, 6), round(y, 6)))
        return points
    points = set()
    for i in range(count):
        offset = 84 + 50 * i + 12
        for j in range(3):
            p = struct.unpack_from("<3f", data, offset + 12 * j)
            if abs(p[2]) < 1e-6:
                points.add((round(p[0], 6), round(p[1], 6)))
    return points


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--output", type=pathlib.Path, default=ROOT / "rust/crates/scad-core/tests/data/tessellation_openscad.tsv")
    ap.add_argument("--openscad", default="openscad")
    args = ap.parse_args()
    exe = shutil.which(args.openscad)
    if not exe:
        raise SystemExit(f"OpenSCAD not found: {args.openscad}")
    spec = importlib.util.spec_from_file_location("scad_tessellation_oracle", ROOT / "scripts/scad_tessellation.py")
    oracle = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(oracle)
    version_proc = subprocess.run([exe, "--version"], text=True, capture_output=True, check=True)
    version = (version_proc.stdout or version_proc.stderr).strip()
    cases = [(r, fn, fa, fs) for r in (0.1, 0.5, 1.0, 2.0, 5.0)
             for fn, fa, fs in ((0, 12, 2), (12, 12, 2), (24, 12, 2), (0, 6, 1), (0, 30, 5))]
    rows = ["radius\tfn\tfa\tfs\tobserved_fragments\toracle_fragments\tstatus\topenscad_version"]
    with tempfile.TemporaryDirectory(prefix="scad-tessellation-") as temp:
        directory = pathlib.Path(temp)
        for i, (r, fn, fa, fs) in enumerate(cases):
            src = directory / f"case_{i}.scad"
            stl = directory / f"case_{i}.stl"
            src.write_text(f"$fn={fn}; $fa={fa}; $fs={fs}; cylinder(h=1, r={r:.17g});\n", encoding="utf-8")
            proc = subprocess.run([exe, "-o", str(stl), str(src)], text=True, capture_output=True)
            if proc.returncode != 0:
                raise SystemExit(f"OpenSCAD failed case {i}: {proc.stderr}")
            observed = len(binary_stl_vertices(stl))
            expected = oracle.fragments_for_r(r, fn, fa, fs)
            status = "match" if observed == expected else "mismatch"
            rows.append(f"{r:.17g}\t{fn}\t{fa}\t{fs}\t{observed}\t{expected}\t{status}\t{version}")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text("\n".join(rows) + "\n", encoding="utf-8")
    mismatches = sum(row.split("\t")[6] != "match" for row in rows[1:])
    print(f"wrote {len(rows)-1} rendered cases ({mismatches} mismatches) to {args.output}")
    if mismatches:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
