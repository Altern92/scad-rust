# Upstream migration target e32f860

This contract pins the next parity target and the core tools used to compare it.
The older d9bb7cc contract remains the historical reference.

Run the fit checks from the scad-modeler directory with the pinned Python and
OpenSCAD on PATH and a local Git mirror that contains e32f860.

```bash
bash tests/diff/run_diff.sh check_fits \
  --oracle-contract contract/upstream/e32f860 \
  --oracle-repo "$SCAD_ORACLE_REPO" --rust-bin "$SCAD_CHECK_BIN"
```

The fit comparison for this target includes the solid-cylinder rejection case
from upstream audit A13.
