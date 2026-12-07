# STEP import levels

Status reflects the tests currently in this repository. A test name is given in every cell that has coverage.

| Level | Truck path | OCCT path |
| --- | --- | --- |
| L1: plane faces / simple solids | Supported for a native box; `exports_a_native_step_box` and `closed_stl_can_be_exported_as_step_and_checked_against_the_original` | Not yet (no per-level planar-solid OCCT test) |
| L2: curved analytic surfaces | Supported for a cylinder; `imports_analytic_cylinder_fixture_and_round_trips_as_stl`. Other surfaces below are not yet covered | Supported for sphere and cone; `occt_imports_sphere_and_cone_and_rejects_mismatched_stl` |
| L3: assemblies | INCONCLUSIVE by design if the assembly cannot be proven; a transformed AP214-style two-solid structure is exercised by `imports_external_step_assembly_with_child_placements` | Not yet (no assembly OCCT test) |
| L4: part IDs and instance transforms in JSON | Not yet; `import-step --json` part metadata is not implemented | Not yet |
| L5: materials | Not yet | Not yet |
| L6: PMI | Not yet | Not yet |
| L7: GD&T | Not yet | Not yet |
| L8: B-rep export | Not yet | Not yet |

Truck's current proof policy leaves unsupported free-form surfaces INCONCLUSIVE; it does not claim analytic
volume or area for them. The curved tessellation tolerance is 0.001 mm, with a refined 0.0005 mm pass used
to check convergence. The current integration tests do not yet assert every level's exact CLI exit code or
compare all requested analytic area and volume values. The AP214 assembly fixture documents the
`SHAPE_REPRESENTATION`, `REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION`, and
`ITEM_DEFINED_TRANSFORMATION` entities; dedicated NAUO product-instance metadata coverage remains to be added.

The `bench/external` import-step cases are absent from this checkout, so external benchmark parity was not run.
