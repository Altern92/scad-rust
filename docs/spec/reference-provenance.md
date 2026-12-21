# Reference value provenance (AC-R30.1)

Where every reference value used by a test or benchmark comes from. AC-R30.1 asks that a reference
value comes from a source the model's author did not produce: a human-approved requirement, an
analytic formula, an independent solver or tool, an external model, a standard, a datasheet or a
measurement. A value whose only source is this repository's own code or an LLM is marked
**UNSOURCED** and repeated in the list at the end. No source was invented for it.

Columns:

- **File / test**: the file holding the value and the test or script that compares against it.
- **Value(s)**: the value or the kind of value the file holds.
- **Source**: standard, paper (DOI where known), published dataset or exam, independent tool with
  version, or a hand calculation shown in the file.
- **Author-produced**: "no" when the number was produced outside this repository (standard,
  paper, dataset, independent tool). "yes" when this repository's authors (the owner and the AI
  agents that write scad-rust) wrote or computed it; the row then says what makes it checkable.

`scad-modeler/rust/crates/scad-core/tests/reference_provenance.rs` fails when a golden or oracle
file, a `tests/data` table, a genkit expected message or a bench expected file (`bench/**` and
`scad-modeler/bench/**` `.tsv`, `.csv`, `.toml`, and `bench/reference/run.sh`) is not listed below
by its repository path in backticks.

## 1. Golden and oracle files

| File / test | Value(s) | Source | Author-produced |
|---|---|---|---|
| `scad-modeler/rust/crates/scad-mesh/tests/data/mesh_golden.tsv` read by `scad-modeler/rust/crates/scad-mesh/tests/golden_load.rs` (`golden_load_matches_trimesh_processed_counts`) | vertex and face counts of 10 STL fixtures | trimesh 5.2.0 (`process=True`), run from upstream oracle commit e42df09; versions in `scad-modeler/contract/oracle_env.txt` | no (independent library); harness by the authors |
| `scad-modeler/rust/crates/scad-mesh/tests/data/mesh_metrics.tsv` read by `scad-modeler/rust/crates/scad-mesh/tests/golden_metrics.rs` (`golden_topology_matches_trimesh`, `golden_metrics_match_trimesh`, `golden_topology_keeps_point_touching_faces_as_separate_groups`) | Euler number, bodies, watertight, winding, bounds, area, volume | trimesh 5.2.0 per the test names; the file itself has no oracle header. Box rows are hand-checkable (arm.stl: 40 x 4 x 4 box, area 672, volume 640) | no (independent library); provenance header missing |
| `scad-modeler/rust/crates/scad-mesh/tests/data/mesh_boolean.tsv` read by `scad-modeler/rust/crates/scad-mesh/tests/golden_boolean.rs` (`golden_boolean_matches_python_manifold`, `golden_boolean_rejects_invalid_inputs`) | intersection volumes (e.g. p27_overlap 7907.2416 mm³) | manifold3d 3.5.4 with trimesh 5.2.0 (file header) | no |
| `scad-modeler/rust/crates/scad-mesh/tests/data/mesh_closest.tsv` read by `scad-modeler/rust/crates/scad-mesh/tests/golden_closest.rs` (`golden_closest_matches_trimesh_surface_projection`) | closest surface points and distances on blk_655.stl | trimesh 5.2.0, oracle commit e42df09 (file header) | no |
| `scad-modeler/rust/crates/scad-mesh/tests/data/mesh_contains.tsv` read by `scad-modeler/rust/crates/scad-mesh/tests/golden_contains.rs` (`golden_contains_matches_trimesh_on_watertight_meshes`) | inside/outside bits for 10 000 seeded points per mesh | trimesh 5.2.0, oracle commit e42df09 (file header) | no |
| `scad-modeler/rust/crates/scad-mesh/tests/data/mesh_distance.tsv` read by `scad-modeler/rust/crates/scad-mesh/tests/golden_distance.rs` (`golden_distance_matches_fcl_minimum_separation_and_pair_set`) and `scad-modeler/rust/crates/scad-mesh/tests/golden_contact.rs` (`golden_contact_matches_fcl_collision_pair_set_and_prediction`) | collision flags and minimum separations | python-fcl 0.7.0.11 with trimesh 5.2.0 (file header) | no |
| `scad-modeler/rust/crates/scad-mesh/tests/data/mesh_rays.tsv` read by `scad-modeler/rust/crates/scad-mesh/tests/golden_ray.rs` (`golden_ray_matches_trimesh_intersections`) | ray hits, distances, hit points | trimesh 5.2.0 `ray_triangle` (file header) | no |
| `scad-modeler/rust/crates/scad-mesh/tests/data/mesh_sections.tsv` read by `scad-modeler/rust/crates/scad-mesh/tests/golden_section.rs` (`golden_section_matches_bore_fixture_loops`) | closed-loop areas of Z sections | analytic: 30 x 30 = 900 mm² outer square; bore = regular n-gon area (n/2) r² sin(2π/n) with n from OpenSCAD's fragment rule (Ø6.6, n 64: 34.15701; Ø8, n 8: 45.25483; Ø8, $fa 2/$fs 0.3 gives n 84: 50.21862). Re-derived for this document; the file has no header | yes (values), checkable by the formula |
| `scad-modeler/rust/crates/scad-core/tests/data/tessellation.tsv` read by `scad-modeler/rust/crates/scad-core/tests/tessellation.rs` (`tessellation_matches_python_oracle_golden_table`) | fragment counts, across-flats deficit, bbox error bound (≥ 500 rows) | upstream Python skill (own code) re-implementing OpenSCAD `get_fragments_from_r`; fragment counts are cross-checked by OpenSCAD renders in the next row; the deficit and bbox columns have no second source | yes: **UNSOURCED** (deficit and bbox columns) |
| `scad-modeler/rust/crates/scad-core/tests/data/tessellation_openscad.tsv` read by `tessellation.rs` (`tessellation_open_scad_rendered_cases_match_python_oracle`) | observed fragment counts of rendered circles | OpenSCAD 2026.10.11 renders (version in each row) | no |
| `scad-modeler/rust/crates/scad-core/src/markers_oracle.json` read by `scad-modeler/rust/crates/scad-core/src/markers.rs` (`markers_match_python_oracle`) | accepted / rejected marker lines | upstream Python skill's marker parser (own code): a parity contract | yes: **UNSOURCED** |
| `scad-modeler/rust/crates/scad-check/tests/fixtures/pmi/nist_grep_oracle_counts.csv` read by `scad-modeler/rust/crates/scad-checks/src/pmi.rs` (`nist_oracle_counts_when_directory_is_configured`; runs only with `SCAD_NIST_PMI_DIR`) | per-file counts of AP242 PMI entity names in the NIST PMI STEP files | NIST PMI STEP files (public domain), counted with grep, not by the parser under test | counts: yes (grep run by the authors, reproducible); data: no |
| `scad-modeler/rust/crates/scad-mesh/tests/golden_boolean.rs`, `scad-modeler/rust/crates/scad-mesh/tests/golden_closest.rs`, `scad-modeler/rust/crates/scad-mesh/tests/golden_contact.rs`, `scad-modeler/rust/crates/scad-mesh/tests/golden_contains.rs`, `scad-modeler/rust/crates/scad-mesh/tests/golden_distance.rs`, `scad-modeler/rust/crates/scad-mesh/tests/golden_load.rs`, `scad-modeler/rust/crates/scad-mesh/tests/golden_metrics.rs`, `scad-modeler/rust/crates/scad-mesh/tests/golden_ray.rs`, `scad-modeler/rust/crates/scad-mesh/tests/golden_section.rs` | test code only; values come from the data files above | see the data rows | n/a |

## 2. External datasets and published references used by tests

| File / test | Value(s) | Source | Author-produced |
|---|---|---|---|
| `scad-modeler/rust/crates/scad-checks/tests/fixtures/nist_ats/` read by `scad-modeler/rust/crates/scad-checks/src/metrology/fit.rs` (`every_nist_reference_pair_matches`) | 240 least-squares reference fits (line, plane, circle, sphere, cylinder, cone) | NIST Algorithm Testing System L2 reference pairs, downloaded 2026-12-09, byte for byte (folder README) | no |
| `scad-modeler/rust/crates/scad-check/tests/fixtures/pmi/nist_ctc_01_asme1_ap242-e1.stp` read by `scad-modeler/rust/crates/scad-check/tests/occt_step_cli.rs` (`nist_ap242_gvp_are_checked_against_occt_mesh`, `nist_ap242_gvp_volume_five_percent_high_fails`, `export_step_preserves_nist_solid_count_and_rejects_garbage`), `scad-modeler/rust/crates/scad-checks/src/pmi.rs` (`nist_ctc01_counts_and_semantic_rules_match_published_oracle`), `scad-modeler/rust/crates/scad-checks/src/step.rs` (`scanner_reads_gvp_from_nist_fixture_and_finds_context_units`) | geometric validation properties (volume, area, centroid) and PMI counts (FLATNESS 1, PERPENDICULARITY 1, POSITION 2, SURFACE_PROFILE 2, DATUM_SYSTEM 2, DATUM_FEATURE 3, DATUM 3, DIMENSIONAL_SIZE 9, DIMENSIONAL_LOCATION 2) | NIST PMI STEP files (public domain): the GVPs are written in the file by NIST; the PMI counts match the grep oracle row above | no (GVP); counts as above |
| `scad-modeler/rust/crates/scad-checks/src/step.rs` (`nist_ctc_04_density_excerpt_reads_1000_kg_m3_and_rejects_unknown_units`) | density 1000 kg/m³ | verbatim excerpt of NIST `nist_ctc_04_asme1_ap242-e1.stp` entities #18072-#18082 | no |
| `scad-modeler/rust/crates/scad-check/tests/cswa_mass_cli.rs` (`cswa_reference_masses_and_wrong_hole`), fixture `scad-modeler/rust/crates/scad-check/tests/fixtures/cswa_tool_block.scad` | Tool Block Q3-Q6 masses 939.54, 1032.32, 628.18, 432.58 g at 7.9 g/cm³, ±1 % | published CSWA practice exam answers, via upstream `bench/cswa/tool_block.scad` at openscad-cad-skills 3fa5f1f (see `bench/reference/README.md`) | masses: no; the SCAD model: yes |
| `scad-modeler/rust/crates/scad-check/tests/x4_ct_end_to_end.rs` (`nist_ammt_x4_surface_registers_and_compares_to_cad`) | no expected deviation value is asserted; thresholds (3.0 mm match distance, ±0.1 mm tolerance) are test parameters | NIST AMMT X4 CT and CAD meshes, fetched by `bench/x4/fetch.sh` | data: no; thresholds: chosen by the authors |
| `scad-modeler/rust/crates/scad-checks/tests/fixtures/calculix_cube_real.dat` read by `scad-modeler/rust/crates/scad-checks/src/compare.rs` and `scad-modeler/rust/crates/scad-check/tests/compare_cli.rs` | stresses of one C3D8 10 mm cube | output of CalculiX `ccx` 2.23 for `calculix_cube_real.inp` | no (independent solver) |
| `scad-modeler/rust/crates/scad-checks/tests/fixtures/calculix_compare.dat`, `scad-modeler/rust/crates/scad-checks/tests/fixtures/gcode/` | parser inputs (round numbers, synthetic G-code) | written by hand as format samples; no physical reference value | yes (format samples, not references) |
| `scad-modeler/rust/crates/scad-checks/tests/fixtures/step/analytic-*.step` read by `scad-modeler/rust/crates/scad-check/tests/step_cli.rs` (`truck_imports_analytic_cylinder_with_analytic_volume_and_area`) | cylinder r 3, h 8: volume π·3²·8, area 2π·3·(3 + 8) | analytic formula in the test; STEP written by Open CASCADE 7.8 | formula: no; fixture: yes |
| `scad-modeler/rust/crates/scad-check/tests/occt_step_cli.rs` (`export_step_round_trips_an_exact_sphere_and_checks_its_gvp`, `occt_check_step_rejects_a_sphere_with_wrong_analytic_volume`) | sphere volume 4/3·π·r³ | analytic formula in the test | no |
| `scad-modeler/rust/crates/scad-check/tests/fixtures/cadengbench_000333_unsupported.step`, `scad-modeler/rust/crates/scad-check/tests/fixtures/cadengbench_000522_unproven.step` read by `step_cli.rs` | expected unsupported / unproven import outcome | CADEngBench P sample files (see `bench/external/README.md`) | file: no; expected outcome: yes |
| `scad-modeler/rust/crates/scad-checks/tests/metamorphic.rs` (`raising_fn_moves_the_measured_diameter_toward_the_analytic_value`), data `scad-modeler/rust/crates/scad-checks/tests/data/metamorphic/` | measured across-flats equals 10·cos(π/n) within 0.002 mm and approaches the Ø10 nominal as `$fn` rises | analytic regular-polygon formula in the test; meshes rendered by OpenSCAD from `hole_plate.scad` | no |
| `scad-modeler/rust/crates/scad-core/src/convergence.rs` (`celik_worked_example_matches_input_literals`) | p 1.78617, φ_ext 0.971300, GCI21 0.1031 % | Celik et al., J. Fluids Eng. 130(7) 078001 (2008), DOI 10.1115/1.2960953, NASA NPARC worked example | no |
| `scad-modeler/rust/crates/scad-checks/src/metal_strength.rs` (`shigley_example_6_2_is_a_basquin_oracle`) | Basquin life of Shigley Example 6-2 | Shigley's Mechanical Engineering Design, Example 6-2 | no |

## 3. Benchmarks

| File / test | Value(s) | Source | Author-produced |
|---|---|---|---|
| `bench/reference/run.sh` (and its `bench/reference/README.md`); Rust: `scad-modeler/rust/crates/scad-check/tests/reference_bench.rs` (`reference_value_port_matches_hand_calculated_geometry`, `reference_loop_gate_accepts_control_and_rejects_weakened_seed`) | per-case verdicts and values: plate through-holes 11, bore across-flats 11.986, ligament 4.3; enclosure penetration 0.300, overlap 97.74 mm³, ring 14/18 and 6/18; gear centre distance 38.845 (profile-shifted, Newton on inv αw), ratio error −0.0333; fit clearance 0.5 / interference 0.2 | hand calculations from the stated dimensions, each formula written in the README table; gear formula is the standard profile-shift centre distance | yes, checkable from the formulas shown |
| `bench/external/cases.tsv` run by `bench/external/run.sh` | allowed exit codes and expected bounding boxes for 98 cases | Thingi10K `geometry_data.csv` defect labels; CADTestBench bounding-box tests; CADEngBench OCC boxes (`fact_packet.json`, `execution.json`); each row has URL, licence, SHA-256. Defect labels are re-checked by `bench/external/mesh_facts.py` (own script, independent of scad-check) | no |
| `bench/ccd/miss_cases.tsv` replayed by `scad-modeler/rust/crates/scad-checks/src/motion_sweep/tests.rs` (`ccd_miss_table_matches_current_motion_sweep`) | contact interval 2·asin(w/R) (deg), Vmax R·π/180; every row is a real contact | analytic (formulas in `bench/ccd/README.md`). The `detected`, `predicted_miss` and `observed_miss` columns are outputs of motion-sweep and its legacy heuristic, recorded for regression, not references | intervals: yes, analytic; detection columns: **UNSOURCED** as references (own code output) |
| `bench/repair/cases.tsv` run by `bench/repair/run.sh` | expected repair class per seeded case (fixable, not_repairable_protected, not_repairable_no_range, fix_breaks_other_check) | label derived by hand from each fixture project's declared range and protection; the proposed repair is then judged by an independent `validate --all` run | yes (labels from fixture declarations) |
| `bench/quiddity-spike/truth.csv` written by `scad-modeler/rust/crates/scad-check/examples/quiddity_truth.rs` | hole count, diameter, axis point, volume 40·30·12 − n·π·(d/2)²·12 | analytic: the generator places the holes itself and computes the volume by formula (e.g. generated_01: 14098.407105) | yes, checkable from the formula |
| `scad-modeler/bench/fea/benchmarks.toml` read by `scad-modeler/rust/crates/scad-check/tests/fea_gmsh.rs` | see the six benchmark rows below | per benchmark `source`, `source_url`, `source_status`; values recomputed in python3 when gathered (file header) | see rows |
| `benchmarks.toml` `cantilever_tip_load` (`cantilever_analytic_benchmark_gates_measured_mesh_series`, `cantilever_calculix_matches_toml_targets_and_internal_deflection`) | tip deflection 3.047619 mm, mid-length stress 24.0 MPa | Bucciarelli, MIT 1.050 notes ch. 10, v_max = PL³/(3EI) (primary) | no |
| `benchmarks.toml` `plate_hole_tension` (`plate_hole_tension_benchmark_passes_and_wrong_reference_fails`) | Kt_net 2.7319 / 2.3576 / 2.1570 at d/W 0.1 / 0.3 / 0.5 | Deghboudj, Satha, Boukhedena, UPB Sci. Bull. Series D (Howland/Heywood fit) (secondary) | no |
| `benchmarks.toml` `thick_cylinder_internal_pressure` (`thick_cylinder_pressure_benchmark_probes_inner_and_outer_surfaces`) | hoop 166.667 / 66.667 MPa, radial −100 MPa, axial 33.333 MPa | Lamé, Shigley 8th ed. eqs. 3-49, 3-51 (primary) | no |
| `benchmarks.toml` NAFEMS LE1 (`nafems_le1_load_resultant_and_stress_benchmark`) | σ_yy at D 92.7 MPa | NAFEMS TNSB Rev. 3 (1990) LE1, read via COMSOL and Altair documents (secondary) | no |
| `benchmarks.toml` `cantilever_modal` (`cantilever_modal_analytic_benchmark_checks_three_modes_and_density_mutation`) | 41.78, 261.80, 733.06 Hz | mode 1 coefficient 3.516 from Blevins (1981) via OSTI 1666205; the βL roots of cos x cosh x = −1 for modes 2 and 3 (4.694091, 7.854757) were computed by bisection by Claude and a research agent, with no cited table | mode 1: no; modes 2-3: **UNSOURCED** (LLM-computed roots) |
| `benchmarks.toml` `gci_worked_example` (`celik_worked_example_matches_input_literals`) | p, φ_ext, GCI21 | Celik et al. 2008, DOI 10.1115/1.2960953 | no |
| `bench/2026-12-03/*.json`, `bench/2026-12-05/p68-baseline.json`, `bench/RESULTS_2026-12-04.md`, `bench/repair/RESULTS.md`, `bench/H4_MUTANTS.md`, `bench/quiddity-spike/REPORT.md` | measured results of past runs | records of scad-check output; no test compares against them | not references |

## 4. Formula registry reference tests

Each formula in `scad-modeler/formulas/<ID>.toml` names a reference test, its source and a
`source_status` (`verified` = the value was read in the source; `secondary` = read in a document
that reproduces the source). Full citations, URLs and assumptions are in the TOML;
`scad-modeler/rust/crates/scad-core/tests/formula_registry.rs` checks that every entry and test exists.
Paths below are relative to `scad-modeler/rust/crates/`.

| ID | Reference test | Source (short; full in the TOML) | Status | Author-produced |
|---|---|---|---|---|
| BEAM-012 | `scad-checks/src/strength.rs::formula_beam_012_reference_hollow_shaft` | MIT OCW 16.001 Unified Engineering: Materials and Structures, Fall 2021 | verified | no |
| BEAM-015 | `scad-checks/src/strength.rs::formula_beam_015_reference_euler_column` | Euler: MIT OCW 16.001 Fall 2021 | verified | no |
| BOLT-001 | `scad-checks/src/metal_strength.rs::formula_bolt_001_reference` | ISO 898-1:1978, §7, Table 6, “Minimum ultimate tensile loads — ISO metric coarse thread,” nominal stress area | secondary | no |
| BOLT-004 | `scad-checks/src/metal_strength.rs::formula_bolt_004_reference` | Shigley’s Mechanical Engineering Design, 9th edition, Chapter 8 publisher slides, slide 41, Eqs. | secondary | no |
| BOLT-005 | `scad-checks/src/metal_strength.rs::formula_bolt_005_reference` | R. T. Barrett, Fastener Design Manual, NASA Reference Publication 1228, March 1990, p. 13 | verified | no |
| BOLT-006 | `scad-checks/src/metal_strength.rs::formula_bolt_006_reference` | Shigley’s Mechanical Engineering Design, 9th edition, Chapter 8 publisher slides, slide 61, Eq. | verified | no |
| BOLT-007 | `scad-checks/src/metal_strength.rs::formula_bolt_007_reference` | Shigley’s Mechanical Engineering Design, 9th edition, Chapter 8 publisher slides, slide 68, Eq. | verified | no |
| BOLT-010 | `scad-checks/src/strength.rs::formula_bolt_010_reference_m3_pullout` | NBS Handbook H28 | verified | no |
| COL-001 | `scad-checks/src/fasteners.rs::formula_col_001_reference_unit_spheres` | Wikipedia, “Distance | secondary | no |
| COL-003 | `scad-mesh/src/boolean_cpp.rs::symmetric_difference_of_cubes_notched_at_different_corners_is_16_mm3` | E. W. Weisstein, “Symmetric Difference,” MathWorld | secondary | no |
| COL-007 | `scad-checks/src/collisions.rs::formula_col_007_reference_aabb_gap` | Eigen 5.0.1 AlignedBox::squaredExteriorDistance, AlignedBox.h | secondary | no |
| FAT-004 | `scad-checks/src/metal_strength.rs::formula_fat_004_reference` | University of Anbar, “3.1 Characterizing Fluctuating Stresses,” p. 6, eq. 3-23 | secondary | no |
| FAT-006 | `scad-checks/src/metal_strength.rs::formula_fat_006_reference` | University of Anbar, “3.1 Characterizing Fluctuating Stresses,” p. 6, eq. 3-24 | secondary | no |
| FAT-007 | `scad-checks/src/metal_strength.rs::formula_fat_007_reference` | University of Anbar, “3.1 Characterizing Fluctuating Stresses,” p. 6, eq. 3-25 | secondary | no |
| FAT-008 | `scad-checks/src/metal_strength.rs::formula_fat_008_reference` | Shigley’s Mechanical Engineering Design, 11th edition, Chapter 6 Solutions Manual, Prob. 6-1 | secondary | no |
| FAT-009 | `scad-checks/src/metal_strength.rs::formula_fat_009_reference` | Shigley’s Mechanical Engineering Design, 11th edition, Chapter 6 Solutions Manual, Prob. 6-12 and 6-14, Eq. | secondary | no |
| FAT-010 | `scad-checks/src/metal_strength.rs::formula_fat_010_reference` | Shigley's Mechanical Engineering Design, 10th ed., Eqs. 6-13 through 6-16. | secondary | no |
| FAT-011 | `scad-checks/src/metal_strength.rs::formula_fat_011_reference` | Palmgren | secondary | no |
| GEAR-013 | `scad-checks/src/motion_sweep/tests.rs::formula_gear_013_reference` | KHK Gears, Gear Technical Reference, Technical Data §3.5 “Undercutting,” eqs. | verified | no |
| GEO-002 | `scad-checks/src/fasteners.rs::formula_geo_002_reference_point_distance` | E. W. Weisstein, “Distance,” MathWorld, eq. | verified | no |
| GEO-006 | `scad-checks/src/printability/p38_overhang.rs::formula_geo_006_reference_overhang_angle` | E. W. Weisstein, “Dot Product,” eq. | verified | no |
| GEO-007 | `scad-checks/src/assembly_sequence.rs::formula_geo_007_reference_directional_travel` | E. W. Weisstein, “Dot Product,” eq. | verified | no |
| GEO-010 | `scad-checks/src/attachment.rs::formula_geo_010_reference_plane_distance` | E. W. Weisstein, “Point-Plane Distance,” eq. | verified | no |
| GEO-012 | `scad-checks/src/motion_sweep.rs::formula_geo_012_reference_rigid_transform` | E. W. Weisstein, “Euclidean Motion,” affine map with orthogonal linear part | verified | no |
| MASS-002 | `scad-checks/src/volume_formula.rs::formula_mass_002_004_005_reference_faceted_and_ideal_volumes` | OpenStax, Calculus Volume 1 | verified | no |
| MASS-004 | `scad-checks/src/volume_formula.rs::formula_mass_002_004_005_reference_faceted_and_ideal_volumes` | OpenStax, Calculus Volume 1 | verified | no |
| MASS-005 | `scad-checks/src/volume_formula.rs::formula_mass_002_004_005_reference_faceted_and_ideal_volumes` | OpenStax, Calculus Volume 1 | verified | no |
| MASS-007 | `scad-checks/src/dynamics.rs::formula_mass_011_014_reference_mirtich_tetrahedron` | Brian Mirtich, 'Fast and Accurate Computation of Polyhedral Mass Properties', journal of graphics tools 1 | verified | no |
| MASS-011 | `scad-checks/src/dynamics.rs::formula_mass_011_014_reference_mirtich_tetrahedron` | Brian Mirtich, 'Fast and Accurate Computation of Polyhedral Mass Properties', journal of graphics tools 1 | verified | no |
| MASS-012 | `scad-checks/src/dynamics.rs::formula_mass_011_014_reference_mirtich_tetrahedron` | Brian Mirtich, 'Fast and Accurate Computation of Polyhedral Mass Properties', journal of graphics tools 1 | verified | no |
| MASS-013 | `scad-checks/src/dynamics.rs::formula_mass_011_014_reference_mirtich_tetrahedron` | Brian Mirtich, 'Fast and Accurate Computation of Polyhedral Mass Properties', journal of graphics tools 1 | verified | no |
| MASS-014 | `scad-checks/src/dynamics.rs::formula_mass_011_014_reference_mirtich_tetrahedron` | Brian Mirtich, 'Fast and Accurate Computation of Polyhedral Mass Properties', journal of graphics tools 1 | verified | no |
| NUM-001 | `scad-checks/src/check_features.rs::formula_num_001_reference_r25_n112` | E. W. Weisstein, 'Sagitta', MathWorld | verified | no |
| NUM-003 | `scad-checks/src/check_features.rs::formula_num_003_reference_r25_eps0_010_gives_112` | Inverse of NUM-001: MathWorld 'Sagitta' eq. | verified | no |
| NUM-004 | `scad-checks/src/check_sensitivity.rs::formula_num_004_reference_relative_change` | E. W. Weisstein, “Absolute Error” and “Relative Error,” MathWorld. Repository relative error is the mo | verified | no |
| NUM-007 | `scad-core/src/record.rs::formula_num_007_reference_interval_verdicts` | JCGM 106:2012 Evaluation of measurement data - The role of measurement uncertainty in conformity assessment | secondary | no |
| SNAP-001 | `scad-checks/src/strength.rs::formula_snap_001_002_reference_cantilever` | Bayer MaterialScience LLC, 'Snap-Fit Joints for Plastics - A Design Guide' | verified | no |
| SNAP-002 | `scad-checks/src/strength.rs::formula_snap_001_002_reference_cantilever` | Bayer MaterialScience LLC, 'Snap-Fit Joints for Plastics - A Design Guide' | verified | no |
| SPR-003 | `scad-checks/src/strength.rs::formula_spr_003_004_reference_spring` | Shigley's Mechanical Engineering Design, ch. 10 'Mechanical Springs' lecture slides | secondary | no |
| SPR-004 | `scad-checks/src/strength.rs::formula_spr_003_004_reference_spring` | Shigley's Mechanical Engineering Design, ch. 10 lecture slides | secondary | no |
| TOL-001 | `scad-checks/src/check_fits.rs::verified_iso_286_cells_match_the_pinned_printed_table` | IS 919 | verified | no |
| TOL-002 | `scad-checks/src/check_fits.rs::verified_iso_286_cells_match_the_pinned_printed_table` | IS 919 | verified | no |
| TOL-004 | `scad-checks/src/check_fits.rs::formula_tol_004_reference_clearance_fit` | IS 919 | verified | no |
| TOL-009 | `scad-checks/src/check_stackup.rs::formula_tol_009_reference_worst_case_chain` | F. Scholz, 'Tolerance Stack Analysis Methods: A Critical Review', Boeing Information & Support Services, Resea | verified | no |
| TOL-010 | `scad-checks/src/check_stackup.rs::formula_tol_010_reference_rss_chain` | F. Scholz, 'Tolerance Stack Analysis Methods: A Critical Review', Boeing Information & Support Services, Resea | verified | no |
| TOP-003 | `scad-checks/src/check_topology.rs::formula_top_003_reference_tetrahedron_incidence` | S. Marschner, Cornell CS 569 Lecture 14 “Triangle meshes,” p. 2 | secondary | no |
| WELD-001 | `scad-checks/src/metal_strength.rs::formula_weld_001_reference` | Shigley’s Mechanical Engineering Design, 9th edition, Chapter 9 publisher slides, slides 12, 16 | secondary | no |
| WELD-002 | `scad-checks/src/metal_strength.rs::formula_weld_002_reference` | Shigley’s Mechanical Engineering Design, 9th edition, Chapter 9 publisher slides, slide 19 | secondary | no |
| WELD-003 | `scad-checks/src/metal_strength.rs::formula_weld_003_reference` | Shigley’s Mechanical Engineering Design, 9th edition, Chapter 9 publisher slides, slide 16, Eq. | secondary | no |
| WELD-004 | `scad-checks/src/metal_strength.rs::formula_weld_004_reference` | Shigley’s Mechanical Engineering Design, 9th edition, Chapter 9 publisher slides, slide 30, Fig. 9-17, “Fi | secondary | no |

## 5. Data catalogues read by tests

| File / test | Value(s) | Source | Author-produced |
|---|---|---|---|
| `scad-modeler/components/fasteners.toml` (`scad-modeler/rust/crates/scad-core/src/components.rs` tests; `scad-modeler/rust/crates/scad-checks/src/fasteners/tests.rs`: `iso_4032_m10_16_3_mm_space_fits_but_din_934_default_does_not`, `hex_key_envelope_follows_the_iso_4762_key_size`) | nut AF (DIN 934 / ISO 4032), ISO 4762 screw dimensions, 32 rows | Bossard eShop product pages (BN 116, BN 1983, BN 610), read 2026-12-06, `source_status = "primary"` per row | no |
| `scad-modeler/components/bearings.toml` | 9 deep groove ball bearings d / D / B | SKF product pages, read 2026-12-06, per-row URL | no |
| `scad-modeler/materials/materials.toml` | 6 printed-material elastic and strength profiles | papers with DOI per profile (e.g. Song et al. 2017, Mater. Des. 123:154-164, DOI 10.1016/j.matdes.2017.03.051); `checked_by` says who re-read the source | no; one profile (`checked_by = "research-agent"`) was read only by an AI research agent |
| `scad-modeler/materials/wear.toml` (`scad-modeler/rust/crates/scad-check/tests/wear_cli.rs`, `scad-modeler/rust/crates/scad-check/tests/wear_false_pass_cli.rs`) | PV limits, p_max, v_max | manufacturer data pages (e.g. igus iglidur G V0) with URL per row, `checked_by = "claude"` | no; checked only by Claude |
| `scad-modeler/rust/crates/scad-checks/src/fit_limits.rs` (`verified_iso_286_cells_match_the_pinned_printed_table`, `formula_tol_004_reference_clearance_fit`) | ISO 286 deviations (µm) for 14 classes, 6 size ranges | pinned upstream d9bb7cc table, cross-checked against IS 919 (Part 1):1993 (identical to ISO 286-1) per TOL-001/002 | no |

## 6. Expected messages and fixture expectations

| File / test | Value(s) | Source | Author-produced |
|---|---|---|---|
| genkit expected messages, run by `scad-modeler/tests/genkit/run_all.sh`: `scad-modeler/tests/genkit/expected/boss_bore.txt`, `scad-modeler/tests/genkit/expected/boss_h.txt`, `scad-modeler/tests/genkit/expected/boss_wall.txt`, `scad-modeler/tests/genkit/expected/box_corner_r.txt`, `scad-modeler/tests/genkit/expected/box_fit.txt`, `scad-modeler/tests/genkit/expected/box_floor.txt`, `scad-modeler/tests/genkit/expected/box_hole_fit.txt`, `scad-modeler/tests/genkit/expected/box_hole_range.txt`, `scad-modeler/tests/genkit/expected/box_inset.txt`, `scad-modeler/tests/genkit/expected/box_wall.txt`, `scad-modeler/tests/genkit/expected/br_h.txt`, `scad-modeler/tests/genkit/expected/br_hole_fit.txt`, `scad-modeler/tests/genkit/expected/br_hole_unknown.txt`, `scad-modeler/tests/genkit/expected/br_t.txt`, `scad-modeler/tests/genkit/expected/br_v_hole.txt`, `scad-modeler/tests/genkit/expected/hp_dx.txt`, `scad-modeler/tests/genkit/expected/hp_dy.txt`, `scad-modeler/tests/genkit/expected/hp_grid.txt`, `scad-modeler/tests/genkit/expected/hp_hole_big.txt`, `scad-modeler/tests/genkit/expected/hp_hole_unknown.txt`, `scad-modeler/tests/genkit/expected/lid_clearance.txt`, `scad-modeler/tests/genkit/expected/lid_corner_r.txt`, `scad-modeler/tests/genkit/expected/lid_hole_fit.txt`, `scad-modeler/tests/genkit/expected/lid_hole_range.txt`, `scad-modeler/tests/genkit/expected/lid_inset.txt`, `scad-modeler/tests/genkit/expected/lid_lip.txt`, `scad-modeler/tests/genkit/expected/lid_lip_fit.txt`, `scad-modeler/tests/genkit/expected/lid_t.txt`, `scad-modeler/tests/genkit/expected/lid_wall.txt`, `scad-modeler/tests/genkit/expected/plate_chamfer.txt`, `scad-modeler/tests/genkit/expected/plate_corner_r.txt`, `scad-modeler/tests/genkit/expected/plate_t.txt`, `scad-modeler/tests/genkit/expected/pwh_corner_r.txt`, `scad-modeler/tests/genkit/expected/pwh_fit.txt`, `scad-modeler/tests/genkit/expected/pwh_hole_unknown.txt`, `scad-modeler/tests/genkit/expected/pwh_inset.txt`, `scad-modeler/tests/genkit/expected/pwh_range.txt`, `scad-modeler/tests/genkit/expected/pwh_t.txt`, `scad-modeler/tests/genkit/expected/sh_beam_l.txt`, `scad-modeler/tests/genkit/expected/sh_beam_t.txt`, `scad-modeler/tests/genkit/expected/sh_hook_h.txt`, `scad-modeler/tests/genkit/expected/sh_hook_l.txt`, `scad-modeler/tests/genkit/expected/sh_undercut.txt` | guard messages: input value, threshold and suggested fix (e.g. wall 1.0 < 1.2 mm FDM minimum; clearance 0.05 < 0.15 mm; undercut ≤ 30 % of beam) | the arithmetic in each message follows from the fixture inputs; the thresholds (1.2 mm FDM wall, 0.15 mm FDM clearance, 1.6 mm lid, 2.0 mm boss, 2.5 mm bracket, 30 % undercut, 4 x beam thickness, hole range 3.0-6.5 mm) are the generator's own design rules with no cited source | yes: thresholds **UNSOURCED** |
| `EXPECTED_BBOX`, `EXPECTED_HOLE`, `EXPECTED_THROUGH_HOLES`, `EXPECTED_BODIES`, `EXPECTED_CAVITIES`, `EXPECTED_EXIT` markers in 66 fixture folders under `scad-modeler/tests/fixtures/` and `scad-modeler/examples/` | declared bounding boxes, hole positions and counts, exit codes | written by the fixture author from the fixture's own parameters (hand calculation, usually in a comment next to the marker) | yes; not audited fixture by fixture (see open items) |
| reference STL sets under `scad-modeler/tests/fixtures/*/reference/` | checker inputs, not expected values | rendered by OpenSCAD from the fixture SCAD | n/a |

## UNSOURCED values

Values whose only source is this repository's own code or an LLM. They stay in use as regression
or parity checks but do not count as independent evidence under AC-R30.1.

1. `scad-modeler/rust/crates/scad-core/tests/data/tessellation.tsv`: `across_flats_deficit` and
   `bbox_error_bound` columns, computed by the upstream Python skill. The formula (NUM-001 sagitta)
   is sourced; the tabulated values were not recomputed by an independent tool.
2. `scad-modeler/rust/crates/scad-core/src/markers_oracle.json`: accepted/rejected marker lines from
   the upstream Python skill's own parser.
3. `bench/ccd/miss_cases.tsv`: `detected`, `predicted_miss`, `observed_miss` columns, written from
   motion-sweep's own runs (the contact intervals in the same file are analytic).
4. `scad-modeler/bench/fea/benchmarks.toml` `cantilever_modal`: βL roots and target frequencies
   of modes 2 and 3 (261.80 and 733.06 Hz), computed by Claude and a research agent without a cited table.
5. genkit expected messages (`scad-modeler/tests/genkit/expected/*.txt`): the design-rule
   thresholds listed in section 6.

## Open items (not yet covered by this document)

- Inline literals in unit and integration tests: 87 Rust files under `scad-modeler/rust/crates`
  contain 545 assertion lines with decimal literals (`git grep -cE "assert.*[0-9]+\.[0-9]+"`,
  2026-12-13). The named reference tests are listed above; the rest were not reviewed one by one.
  Most compare against a value derived in the test from its own inputs, but that has not been
  checked for each.
- The `EXPECTED_*` markers of the 66 shell-fixture folders were not audited one by one.
- `mesh_metrics.tsv` and `mesh_sections.tsv` have no oracle header; the trimesh attribution of
  `mesh_metrics.tsv` rests on the test names.
