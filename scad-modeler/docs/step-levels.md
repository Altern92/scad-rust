# STEP import levels

Status reflects the tests currently in this repository. A test name is given in every cell that has coverage.

| Level | Truck path | OCCT path |
| --- | --- | --- |
| L1: plane faces / simple solids | PASS (exit 0) for native box export/import; `exports_a_native_step_box`, `closed_stl_can_be_exported_as_step_and_checked_against_the_original`, `l1_l2_fixtures_have_explicit_truck_exit_codes` | Box volume 480 mm³ and area 376 mm² checked against exact analytic values; verified in ci-full occt job (`occt_imports_sphere_and_cone_and_rejects_mismatched_stl`) |
| L2: curved analytic surfaces | Cylinder PASS (exit 0), volume within 0.1 mm³ and area within 0.5% of πr²h and 2πr(r+h) in `truck_imports_analytic_cylinder_with_analytic_volume_and_area`. Sphere, cone, torus and B-spline fixtures each return NOT CHECKED (exit 2) in `truck_does_not_claim_a_spherical_surface_fixture`, `truck_does_not_claim_a_conical_surface_fixture`, `truck_does_not_claim_a_toroidal_surface_fixture` and `truck_does_not_claim_a_bspline_surface_fixture`; no free-form surface claims PASS. | Analytic sphere and cone checks and sphere wrong-volume rejection are in `occt_imports_sphere_and_cone_and_rejects_mismatched_stl` and `occt_check_step_rejects_a_sphere_with_wrong_analytic_volume`; verified in ci-full occt job. OCCT uses 0.001 mm tessellation deflection, <=0.5% volume error and <=0.5% area error. |
| L3: assemblies | Supported for AP214 product instances connected by `CONTEXT_DEPENDENT_SHAPE_REPRESENTATION`, with per-instance transforms; `imports_external_step_assembly_with_child_placements` and `import_step_json_reports_parts_in_assembly_coordinates_and_rejects_missing_product` | Not yet (no assembly OCCT test) |
| L4: part IDs and instance transforms in JSON | Supported for product name/id, instance ID, 4x3 transform, measured volume and assembly-space bbox; `import_step_json_reports_parts_in_assembly_coordinates_and_rejects_missing_product` | Not yet |
| L5: materials | Not yet | Not yet |
| L6: PMI | Not yet | Not yet |
| L7: GD&T | Not yet | Not yet |
| L8: B-rep export | Not yet | Not yet |

Truck's current proof policy leaves unsupported free-form surfaces INCONCLUSIVE; it does not claim analytic
volume or area for them. The curved tessellation tolerance for Truck is 0.001 mm, with a refined 0.0005 mm pass used
to check convergence. OCCT uses adaptive deflection, with a 0.001 mm attempt and stricter convergence limits. The per-level fixtures are
`analytic-cylinder.step`, `analytic-sphere.step`, `analytic-cone.step`, `analytic-torus.step` and `analytic-bspline.step`.
OCCT feature tests are scheduled for verification in the ci-full occt job; the local sandbox could not build that feature.
The hand-written AP214 fixture `ap214-two-part-assembly.step` cites
`CONTEXT_DEPENDENT_SHAPE_REPRESENTATION`, `REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION`,
`ITEM_DEFINED_TRANSFORMATION`, and `NEXT_ASSEMBLY_USAGE_OCCURRENCE`. Its CLI test checks part names, IDs,
transforms, measured volumes, analytic assembly-space bboxes, and the missing-product usage error. Its two
product definitions share the same analytic box shell, so each transformed occurrence is independently reported
and measured.

The `bench/external` import-step cases are absent from this checkout, so external benchmark parity was not run.
