#!/usr/bin/env python3
"""Generate deterministic Rust golden rows from the pinned Python oracle."""
import argparse
import importlib.util
import itertools
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
DEFAULT_ORACLE = ROOT / "scripts" / "scad_tessellation.py"
DEFAULT_OUTPUT = ROOT / "rust/crates/scad-core/tests/data/tessellation.tsv"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--oracle", type=pathlib.Path, default=DEFAULT_ORACLE)
    parser.add_argument("--output", type=pathlib.Path, default=DEFAULT_OUTPUT)
    args = parser.parse_args()
    spec = importlib.util.spec_from_file_location("scad_tessellation_oracle", args.oracle)
    if spec is None or spec.loader is None:
        raise SystemExit(f"cannot load oracle: {args.oracle}")
    oracle = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(oracle)
    radii = [0.0, 1e-8, 1e-6, 0.01, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 25.0]
    fns = [0.0, 1.0, 2.9, 3.0, 7.8, 12.0, 24.0, 48.0]
    fas = [4.0, 6.0, 12.0, 30.0]
    fss = [0.25, 1.0, 2.0, 5.0]
    rows = ["radius\tfn\tfa\tfs\tfragments\tacross_flats_deficit\tbbox_error_bound"]
    for r, fn, fa, fs in itertools.product(radii, fns, fas, fss):
        d = 2.0 * r
        n = oracle.fragments_for_r(r, fn, fa, fs)
        across = oracle.across_flats_deficit(d, fn, fa, fs)
        bbox = oracle.bbox_error_bound(d, fn, fa, fs)
        rows.append(f"{r:.17g}\t{fn:.17g}\t{fa:.17g}\t{fs:.17g}\t{n}\t{across:.17g}\t{bbox:.17g}")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text("\n".join(rows) + "\n", encoding="utf-8")
    print(f"wrote {len(rows)-1} oracle rows to {args.output}")


if __name__ == "__main__":
    main()
