## Summary

Hardened coverage and release-gate verdicts against stale or incomplete evidence. Check-line failures now remain in the requirement verdict even when detailed records exist; narrow selectors cannot fall back to a passing check line; check-wide requirements account for every applicable part; and measured PASS records whose uncertainty crosses a limit become INCONCLUSIVE. Receipts now reject user `--define` runs and track imported inputs, nested declarations, lock files, external dependencies, and resolved library files. Release gates also block on global failures and bind approvals to the source/declaration snapshot and profile.

Approval requires a quote of at least eight characters, refuses coverage with FAIL, and reports the quote and date. Existing `requirements.lock` approvals become VOID because they do not bind the required profile and source/declaration digest; approve again after validating.

## False-pass regressions covered

- `line_check_failure_beats_a_passing_subcheck_record`: FAIL from a check line beats a passing `volume_formula` record.
- `selected_record_absence_cannot_fall_back_to_a_passing_check_line`: absent joint, scenario, and fits records remain UNVERIFIED despite a passing line.
- `check_wide_coverage_requires_every_part_to_pass`: one part's PASS does not cover another applicable part.
- `dimensions_check_wide_subjects_skip_parts_with_no_bbox`: opted-out parts are excluded from the applicable subject count.
- `coarse_hole_fails_as_inscribed_polygon_and_fine_hole_passes`: a real measured feature record for `hole-128.stl` satisfies that part's check-wide requirement.
- `validate_approval_release_gate_uses_unmodified_real_receipt` and `real_dimensions_records_resolve_the_part_subject`: exercise real `validate --all` receipts through approval, coverage, and release-gate, including evidence minimums.
- `aggregate_check_requirements_use_real_validation_line_records`: checks with no per-part records use their line status; ADVISORY printability does not satisfy PASS, and per-fastener results are not mislabeled as part subjects.

The gear-reduction source-count assertion remains `>=`: receipt snapshots now include resolved library files in addition to the project's rendered sources, so the count can exceed the SCAD source list.
