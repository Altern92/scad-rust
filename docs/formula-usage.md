# Verdict-changing calculation inventory

Scope: calculation-bearing checker functions in `scad-modeler/rust/crates/scad-checks/src/`; parser, file I/O and presentation-only arithmetic are omitted. Function line numbers refer to the current source snapshot. Formula IDs below are only assigned where the catalog names the same calculation; `none` means no clear catalog match. Registry reference is `yes` only when the checker attaches an ID with `scad_core::formula`.

Existing machine-readable entries (25): BEAM-012, BEAM-015, BOLT-010, FAT-010, FAT-011, MASS-002, MASS-004, MASS-005, MASS-007, MASS-011, MASS-012, MASS-013, MASS-014, NUM-001, NUM-003, NUM-007, SNAP-001, SNAP-002, SPR-003, SPR-004, TOL-001, TOL-002, TOL-004, TOL-009, TOL-010.

## Geometry, mesh, dimensions and fit checkers

| Checker / function | Calculation (plain notation) | Inputs and units | Catalog ID | TOML | `scad_core::formula` reference |
|---|---|---|---|---|---|
| `check_topology.rs:28 run_impl` | edge incidence count; closed-manifold condition `count(edge)=2` | triangle vertex indices; dimensionless | TOP-003 | no | no |
| `check_connectivity.rs:80 evaluate` | connected components and cavity count from face adjacency | mesh faces; count | none | — | no |
| `dimensions.rs:523 run_impl` | measured bounds `max(axis)-min(axis)`; deviation `abs(measured-nominal)` | STL coordinates / declared dimensions, mm | GEO-002 (distance); uncertain: tolerance comparison policy is checker-specific | no | yes (record metadata only; see source) |
| `check_fits.rs:114 fit_record` | measured clearance `D_hole-D_peg`; section diameter from extrema in sampled plane | measured mesh diameters, mm | TOL-004 | yes | yes |
| `check_fits.rs:360 area_near` | sampled near-surface area `A * near_count / sample_count` | triangle area, mm²; distance threshold, mm; sample count | none | — | no |
| `check_fits.rs:739 run` | facet radial error `R(1-cos(pi/n))`; conservative verdict interval against limit | measured radius, inferred facet count, mm | NUM-001, NUM-007 | yes | yes |
| `check_features.rs:264 run_impl` | section circle diameter/radius and discrepancy against declared feature size | STL section coordinates and declared dimensions, mm | GEO-002 (distance); uncertain: no direct catalog formula for feature recognition | no | yes (metadata attached in record path) |
| `check_silhouette.rs:313 run` | point-to-profile / profile deviation test using fixed tolerance | projected coordinates and tolerance, mm | GEO-002 (distance); uncertain: algorithm-specific silhouette distance | no | no |
| `check_proportions.rs:78 run` | ratios of measured extents, `extent_i/extent_j` | STL extents, mm; dimensionless output | none | — | no |
| `collisions.rs:480 evaluate_pairs` | AABB gap `sqrt(sum(max(0,amin-bmax,bmin-amax)^2))`; overlap test | measured bounds, mm | COL-007 | no | no |
| `check_sensitivity.rs:55 signature` | six-value geometry signature and relative change `abs(a-b)/max(abs(a),floor)` | STL extents/volume-like metrics; mm, mm³, dimensionless | NUM-004 | no | no |
| `check_stackup.rs:32 band`, `:83 evaluate` | worst-case chain `sum(a_i X_i)` / half-width `sum(abs(a_i)t_i)`; RSS `sqrt(sum((a_i sigma_i)^2))` | declared dimensions/tolerances, mm; coefficients dimensionless | TOL-009, TOL-010 | yes | yes |
| `check_relations.rs:518 check` | geometric relation residuals and bounds comparisons | measured geometry and declared limits, mm / degrees | none | — | no |
| `check_service_envelope.rs:41 run` | envelope containment by componentwise bound comparisons | declared/measured bounds, mm | none | — | no |

## Mass, strength, dynamics and FEA checkers

| Checker / function | Calculation (plain notation) | Inputs and units | Catalog ID | TOML | `scad_core::formula` reference |
|---|---|---|---|---|---|
| `volume_formula.rs:326 evaluate` | primitive volume expressions (box `abc`, cylinder `pi*r²*h`, cone `pi*r²*h/3`, sphere `4*pi*r³/3`, faceted cylinder) | declared primitive dimensions, mm; volume mm³ | MASS-002, MASS-004, MASS-005 (box has no clear assigned ID in this implementation) | yes for listed IDs | yes |
| `strength.rs:307 section_stress` | stress from section force/moment resultants; stress ratio `allowable/applied` | measured section geometry, mm; load N/N·mm; stress Pa or MPa | BEAM-007, BEAM-012, BEAM-015, BOLT-010 where applicable | yes | yes |
| `strength.rs:433 check_load` | axial/bending/shear stress combination and margin against material limit | mesh section, load declarations and material strengths; mm, N, MPa | uncertain: related beam/bolt IDs but exact combined rule not uniquely identified | yes for attached IDs | yes |
| `metal_strength.rs:521 run` | section properties and stress / allowable checks for metal processes | mesh dimensions mm, loads N/N·mm, material MPa | uncertain: catalog entries do not clearly identify all process-specific rules | varies | no direct registry reference found |
| `dynamics.rs:364 run` | tetrahedral volume and centroid; inertia tensor; axis inertia; required torque `(Jm+J/(i² eta))*alpha*i +(Tl+Tf)/(i*eta)` and force `m*a+load+friction` | mesh mm; density kg/m³; mass kg; inertia kg·m²; torque N·m; acceleration SI | MASS-007, MASS-011–014; torque/force equations `none` | yes for MASS IDs | yes (MASS metadata; drive calculations not traced) |
| `fea/solve.rs:614 distance` | Euclidean node/point distance used in mesh construction | mesh coordinates, mm | GEO-002 | no | no |
| `fea.rs:344 evaluate` | computed displacement/stress compared with declared limits and safety factor | solver output mm/MPa; limits mm/MPa | NUM-007 (verdict interval rule only if uncertainty bounds are present); otherwise none | yes (NUM-007) | no |
| `metal_dfm/sheet.rs:90 check` | bend/edge/feature-rule geometric thresholds | measured dimensions, mm, angles degrees | none | — | no |
| `metal_dfm/cnc.rs:133 check` | tool/access/feature geometric threshold calculations | measured dimensions, mm | none | — | no |
| `metal_dfm/weld.rs:64 check` | weld clearance origins and spacing from standoff/diameter | declared weld geometry, mm | none | — | no |

## Motion, assembly and remaining geometry verdicts

| Checker / function | Calculation (plain notation) | Inputs and units | Catalog ID | TOML | `scad_core::formula` reference |
|---|---|---|---|---|---|
| `motion_sweep.rs:1495 evaluate` | rigid transform of vertices; minimum separation/clearance over sampled poses; compare with allowed penetration | mesh mm; pose radians/mm; clearance mm | GEO-012, COL-001; uncertain: sampled minimum is not continuous CCD | no | no |
| `assembly_sequence.rs:81 travel` | directional travel from projected AABB extents | measured bounds, mm; unit direction | GEO-007 | no | no |
| `fasteners.rs:213 check_one` | shank/hole clearance and geometric penetration tests | mesh and fastener dimensions, mm | TOL-004 for diametral clearance | yes | no |
| `fasteners.rs:599 seg_dist` | minimum distance between two line segments | mesh/axis coordinates, mm | COL-001 | no | no |
| `attachment.rs:250 is_locally_plain` | local plane distance and neighborhood flatness against tolerance | mesh coordinates, mm | GEO-010 (plane distance); uncertain: local aggregation rule | no | no |
| `diff.rs:112 volume_bound` | tessellation error bound (surface area × chord error) for volume comparison | mesh area mm², bound mm³ | none (COL-003 lives in `scad_mesh::boolean::symmetric_difference_volume`, used by `model.rs` and `validate.rs`) | no | no |
| `diff.rs:199 compare_part` | geometry/volume/hole deviation comparisons | measured meshes, mm/mm³ | NUM-004, COL-003 (where corresponding metric is used) | no | no |
| `bore_reachability.rs:771 run` | line-of-sight / reach distance and obstruction checks | measured mesh coordinates and declared bore dimensions, mm | COL-001 (distance); uncertain: reachability predicate has no direct catalog match | no | no |
| `subfeature_overlap.rs:106 run` | absolute intersection volume compared with a mm³ threshold (no ratio) | measured overlap volume, mm³ | none (plain boolean intersection volume; COL-008 ratio is not used) | no | no |
| `printability/p38_overhang.rs:259 analyze` | face-normal angle against build direction | triangle normals; degrees | GEO-006 (angle); uncertain: policy threshold is process-specific | no | no |
| `printability/p38_layers.rs:179 analyze` | sliced layer section geometry and per-layer feature comparisons | mesh mm and configured layer height mm | none | — | no |
| `behavior.rs:631 checked_measurement` | measured behavior quantities compared with requirement intervals | measured values and declared limits; mixed SI | NUM-007 only when justified bounds are supplied | yes | no direct reference found |

Other `scad-checks` modules are parsers, policy/declaration validators, render/process orchestration, signing, or report aggregation; they do not contain a distinct engineering calculation that independently changes a geometric/physical verdict. This exclusion includes `model`, `step` import transforms, `receipt_sign`, `process`, `scad_render`, `intake`, `requirements`, `check_plan`, `check_rules`, `check_param_context`, `check_assumptions`, `check_limits`, `margin_provenance`, `dependencies`, `incidents`, `validation_log`, `genkit`, `acceptance`, `slicer_oracle`, `stl_extent`, and orchestration in `validate`.

## Formula entries to add

Sorted by the number of inventoried verdict dependencies (descending; ties alphabetically). These are catalog IDs, not newly invented IDs. Existing IDs intentionally absent from this list already have `.toml` files.

| ID | Verdict-dependent inventory rows |
|---|---:|
| COL-001 | 3 |
| COL-003 | 2 |
| COL-007 | 1 |
| COL-008 | 0 |
| GEO-002 | 3 |
| GEO-006 | 1 |
| GEO-007 | 1 |
| GEO-010 | 1 |
| GEO-012 | 1 |
| GEAR-013 | 1 (motion_sweep.rs bevel undercut, comment reference) |
| FAT-004, FAT-006..009 | 1 (metal_strength.rs fatigue, comment reference) |
| FAT-004, FAT-008..011 | 1 (`metal_strength.rs fatigue_life`, Validation Record formulas) |
| BOLT-001..009, BOLT-011..012 | 1 (metal_strength.rs bolted joint, comment reference; exact set to read from the code) |
| NUM-004 | 2 |
| TOP-003 | 1 |

Unassigned calculations above remain `none` pending catalog review; this report does not propose IDs for them.

Review note (Claude, 2026-12-06): NUM-007 already has a TOML and was removed from the list; GEAR-013, FAT-004/006..009 and the BOLT-0xx set are named in code comments (motion_sweep.rs, metal_strength.rs) without TOML entries and were added.
