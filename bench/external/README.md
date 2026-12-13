# External benchmark subset

98 cases on 59 files from three public sets. Each case names its source URL (pinned to a commit
or dataset revision), licence, file SHA-256, the `scad-check` command, the allowed exit codes and,
where known, the expected bounding box. Every expected result comes from the dataset itself or from
the standalone Rust `mesh_facts.rs` helper, never from `scad-check`.

```sh
bench/external/fetch.sh                        # ~3 MB into ../datasets, checked by SHA-256
SCAD_CHECK_BIN=path/to/scad-check bench/external/run.sh [--only SUBSTRING]
```

`run.sh` exits 0 when every case matches, 1 on any mismatch (a panic, exit 1, a timeout, an exit
outside the allowed set, or a wrong bounding box), 2 when a data file is missing or changed (nothing
checked: run `fetch.sh`), 4 on usage errors. `SCAD_BENCH_DATA` moves the data directory,
`SCAD_BENCH_TIMEOUT` (default 300 s) limits each case. The data is never committed and nothing from
it is executed: the sets ship CadQuery/Python, of which only exported STL/STEP files and
expected values are used. It runs in `ci-full.yml` (scheduled), not in the merge gate.

## Sets

| Set | Files | Cases | Commands | Expected result from |
|---|---|---|---|---|
| [Thingi10K](https://huggingface.co/datasets/Thingi10K/Thingi10K) (per-thing Thingiverse licences: CC-BY, CC-BY-SA, CC-BY-NC, CC-BY-NC-SA) | 29 | 58 | `export-step`, `check-printability` | Thingi10K `geometry_data.csv` defect labels, confirmed by `mesh_facts.rs` |
| [CADPrompt](https://github.com/Kamel773/CAD_Code_Generation) ground-truth STL (no licence file) with [CADTestBench](https://huggingface.co/datasets/dimitrismallis/CADTestBench) tests (MIT) | 10 | 20 | `stl-extent`, `export-step` | CADTestBench `detailed` bounding-box tests (value and relative tolerance as written) |
| [CADEngBench](https://github.com/coderjs-lab/cadengbench) P sample (BenchCAD-derived CC-BY-4.0; Fusion 360 Gallery licence, non-commercial) | 20 | 20 | `import-step` | OCC bounding box in `facts/v2/fact_packet.json` and `replay/*/execution.json` |

Thingi10K classes (by its metadata, small files 3-120 KB): 5 clean, 5 open, 2 "near-closed", 5
non-manifold, 4 misoriented, 4 self-intersecting, 4 with degenerate faces.

## What is expected

- `export-step` must not export a solid from an open, non-manifold or misoriented mesh, or from one with
  a zero-area triangle (no planar B-rep face). Clean meshes and CADPrompt ground truth must export (0).
- `check-printability` must never PASS an open, non-manifold or misoriented mesh: face normals and
  ray casting are not meaningful on it. Clean meshes must be checked (PASS or a printability FAIL).
- `stl-extent` must give the CADTestBench box; `import-step` either does not import (2, 3, 5) or
  produces an STL whose box matches the dataset's OCC box within 0.01 mm.
- Self-intersecting and degenerate meshes in `check-printability`, and self-intersecting meshes in
  `export-step`: only no crash. Neither command claims to detect self-intersection.

"Near-closed" (Thingi10K 69171, 1153645): Thingi10K labels them open because it welds vertices by
exact coordinates; `mesh_facts.rs --weld 1e-8` closes them, as does the trimesh-style weld `scad-check`
uses, so a solid is expected.

## mesh_facts.rs

A standalone Rust stdlib reader (`rustc -O --edition 2024 mesh_facts.rs -o mesh_facts && ./mesh_facts FILE.stl [--weld EPS]`) that shares no code with
`scad-check`. It welds vertices (exactly, or on an EPS grid), then counts edges used once (boundary),
more than twice (non-manifold), twice in the same direction (misoriented), and zero-area faces. Every
Thingi10K case's `why` column holds both the dataset label and this output.

## Found by this subset

- `check-printability` PASSed Thingi10K 103081 (closed, 6 misoriented edges): only watertightness was
  checked, so flipped normals went unnoticed. Fixed: inconsistent winding is DEGRADED (exit 2);
  regression test `printability::tests::inconsistent_winding_is_degraded_not_pass`.
- Fixed: `import-step` returned FAIL (3) for valid solids it cannot read (unsupported surfaces without
  `--features occt`, or a tessellation its closed-mesh proof rejects: CADEngBench 000333, 000338 edit, 000522,
  fusion 001165). These are now not checked (2); the CADEngBench rows allow only 0, 2, 5; regression test
  `step_cli::valid_step_the_native_reader_cannot_prove_is_not_checked_not_fail`. `export-step` exports self-intersecting closed
  meshes (Thingi10K 375236); it does not claim to detect self-intersection.
- Left out because the datasets disagree: CADTestBench's box tests for CADPrompt 00001977 and
  00003247 do not match CADPrompt's own ground-truth STL (0.22 vs 0.203 and 0.75 vs 0.7).
- Not used: CADEngBench FEA (CalculiX) results, because no `scad-check` command consumes them; BenchCAD
  directly, because it ships only CadQuery code and renders, no STL or STEP (its parts enter through the
  CADEngBench sample).
