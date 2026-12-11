# variant_cascade

Fixture for `tests/variant_cascade_cli.rs` (v2.0 item 14: cheap checks before expensive ones in
`scad-check variants`). Started from a copy of `examples/minimal_fit/`: a Ø10 peg in a hole with a 0.5 mm
diametral clearance, which `validate --all` passes.

Changes from `minimal_fit`:

- `params.scad` adds `peg_shift = 0;` and `oval = 1;`. Their nominal values leave the geometry exactly as in
  `minimal_fit`. The modules take the parameters as arguments and `assembly.scad` includes `params.scad`, so a
  variant's `-D` override reaches both the per-part renders and the positioned `MODE="part"` renders.
  - `peg_shift = 1` moves the peg 1 mm sideways into the hole wall: the declared peg/hole contact then overlaps,
    so `collisions` (a cheap check) FAILs.
  - `oval = 1.1` stretches the hole along X. With an `EXPECTED_HOLE` declaration (the test adds it) the section is
    no longer a regular polygon, so `features` (a cheap check) can only answer INCONCLUSIVE ("gauge").
- `wear.json` is `tests/fixtures/wear_audit/cases/igus_50N_100mm2_0p5ms_no_budget.json`, a declaration that
  `check-wear` passes. It makes the expensive gate `wear` actually run, so its records show whether it ran.
