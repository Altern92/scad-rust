# Trimesh oracle semantics (F0-05)

Pinned oracle: `trimesh==5.2.0`, Python 3.12.15, from `contract/oracle_env.txt`.
Source root on the oracle host:
`~/.local/share/scad-modeler/venv/lib/python3.12/site-packages/trimesh/`.
Line numbers below refer to that installed package. Recheck them against the
pinned interpreter with the commands at the end if the environment is rebuilt.

| API | Source lines | Observed contract |
|---|---|---|
| constructor processing | `base.py:109-110, 250-253, 255-310` | `process=True` and `validate=False` are defaults. Processing removes infinite values and merges vertices. Face deduplication/degeneracy removal and normal repair run only when `validate=True`. |
| `merge_vertices` and `tol.merge` | `grouping.py:24-110`, `constants.py:16-35` | Mesh tolerance `tol.merge` is `1e-8`. Default precision is `decimal_to_digits(tol.merge)` (8); coordinate columns are scaled by `10**digits`, rounded to integers and grouped by identical rows. This is quantized-coordinate equality, not pairwise distance `< tol.merge`. UV and vertex-normal columns are included by default when present. Only referenced vertices are considered for face meshes. |
| `Trimesh.contains` | `base.py:3186-3202`, `ray/ray_util.py:8-115`, `ray/ray_triangle.py:156-174` | Delegates to ray `contains_points`. It culls outside the mesh AABB, casts in a fixed default direction both forward and backward, compares odd/even hit parity, and retries disagreeing rays using another direction. Surface-point behavior is documented as undefined. `base.py` documents an error for non-watertight input; retain/test that behavior if the Rust call sites exercise it. |
| `sample_surface` | `sample.py:20-119` | Uses `mesh.area_faces` unless explicit weights are given; cumulative-weight search chooses each face. Point generation uses the triangle point-picking transform and `random_generator(seed)`. `seed` provides repeatability within this oracle, not NumPy-compatible values as a cross-language contract. |
| `sample_surface_even` | `sample.py:201-250`, `points.py:197-260` (`remove_close`) | Defaults radius to `sqrt(mesh.area / (3*count))`; samples `3*count` points, then removes close points. It may return fewer than requested and logs a warning. |
| `is_volume` | `base.py:1763-1782` | Requires `is_watertight`, `is_winding_consistent`, finite center of mass, and `volume > 0.0`. |
| `split` | `base.py:1423-1454`, `graph.py:342-393` | Splits face connectivity using `mesh.face_adjacency`. `only_watertight=True` is the API default, with minimum component length 4 and submesh filtering/repair. With `False`, minimum length is 1. Do not infer that an unqualified `.split()` returns all connected face components. |

## Reproduction

Set `SCAD_PY` to the interpreter recorded in the oracle manifest, then run:

```sh
"$SCAD_PY" - <<'PY'
import trimesh
from trimesh.constants import tol
print("version", trimesh.__version__, "tol.merge", tol.merge)
for x in (0.49e-8, 0.51e-8, 0.99e-8, 1.01e-8):
    mesh = trimesh.Trimesh(
        vertices=[[0, 0, 0], [x, 0, 0], [0, 1, 0]],
        faces=[[0, 1, 2]], process=True,
    )
    print("x", x, "vertices", len(mesh.vertices), "faces", len(mesh.faces))
mesh = trimesh.Trimesh(
    vertices=[[0,0,0],[1,0,0],[0,1,0],[3,0,0],[4,0,0],[3,1,0]],
    faces=[[0,1,2],[3,4,5]], process=False,
)
print("split default", len(mesh.split()),
      "split false", len(mesh.split(only_watertight=False)))
PY
```

Oracle output:

```text
version 5.2.0 tol.merge 1e-08
x 4.9e-09 vertices 2 faces 1
x 5.1e-09 vertices 3 faces 1
x 9.9e-09 vertices 3 faces 1
x 1.01e-08 vertices 3 faces 1
split default 0 split false 2
```

The `4.9e-9` and `5.1e-9` results demonstrate the decimal-bin boundary around
zero: a distance below `tol.merge` does not itself guarantee a merge.
