# CI/CD policy: development first, batch verification later

*Adopted 5 December 2026. Applies to humans and AI agents working on this repository.*

Routine development must not wait for the full test matrix. Fast checks gate every pull request; the expensive checks
run on a schedule against `main`; a release is built only after the full matrix passes for the exact release commit.
What does not change: a check that did not run is never reported as passed, and every new gate needs a negative case
showing it can fail.

## 1. Tiers

| Tier | When | Workflow | What runs | Blocks |
| --- | --- | --- | --- | --- |
| T0 local | while coding | — | `cargo fmt`, `cargo check`, tests of the module you changed | nothing |
| T1 per PR | every PR to `main` (not docs-only) | `ci-fast.yml` | fmt, default-feature and `manifold-rust` workspace clippy, workspace tests with `cargo nextest run --release --profile ci` (all but the slow tests in §8), doc tests, OpenSCAD/BOSL2 shell fixtures in 4 shards (`SCAD_FIXTURE_SHARD=k/4`, reusing the `fast` job's `scad-check`), Linux | that PR's merge |
| T1 deps | PR that touches `Cargo.toml`, `Cargo.lock`, `deny.toml`, toolchain | `ci-deps.yml` | `cargo deny check licenses advisories sources` (all features), MSRV 1.98 | that PR's merge |
| T2 nightly | Tue, Thu, Sat, Sun 01:17 UTC | `ci-nightly.yml` | clippy `-D warnings`, `--no-default-features`, the slow tests of §8 (nextest profile `heavy`; the other workspace tests already run by `ci-fast.yml` on each push to `main`) | nothing (reviewed) |
| T3 full | Mon, Wed, Fri 01:37 UTC; on demand | `ci-full.yml` | full matrix: lint incl. `--all-features`, Linux + macOS tests, OpenSCAD and BOSL2 fixtures, seeded-defect benchmark and reference projects (Linux), Gmsh, OCCT, install test | nothing (reviewed); moves `last-verified` |
| T4 weekly | Saturday 02:07 UTC; on demand | `ci-weekly.yml` | `ci-deps.yml` + release-profile `cargo-mutants --in-place --in-diff` with nextest (`ci` profile), split into 8 shards over at most 4 runners; missed and timed-out mutant lists are independently summarized for the backlog | nothing (reviewed) |
| T5 release | tag `v*` | `release.yml` | calls `ci-full.yml` and `ci-deps.yml` on the tagged commit, then builds archives | the release |

Scheduled times are approximate: GitHub may delay scheduled runs. Docs-only PRs (`docs/**`, `NEXT.md`, `VISION.md`,
`README.md`, `CHANGELOG.md`, `HANDOFF.md`, `.planning/**`, `bench/**/*.md`) run no CI. Skill Markdown (`SKILL.md`,
`references/`) ships with the install and is checked like code.

There is one CI run per PR: `ci-fast.yml` runs on `pull_request` only, not on `push`, and a newer commit on the same PR
cancels the older run.

## 2. `main` and `last-verified`

`main` is the development branch and may contain commits that only passed T1. The tag `last-verified` points to the
newest `main` commit that passed the full matrix (T3); `ci-full.yml` moves it after a green scheduled or manual run on
`main`. For real use, install from `last-verified` or from a release, not from an arbitrary `main` commit:

```bash
git fetch --tags && git checkout last-verified
```

## 3. Rules for agents

1. Do not run the full suite after every change. Run formatting, `cargo check` and the tests of the code you touched,
   aiming for under a minute locally.
2. Do not wait for scheduled checks before starting the next independent task.
3. Keep commits small and independently revertible.
4. Do not repeat another agent's full test procedure unless investigating a specific failure.
5. A change that can turn a FAIL into a PASS (verdict comparisons, limits, parsers, cache invalidation, requirement
   interpretation) needs a targeted regression test that fails on the old code, and the maintainer re-runs it before
   merge. Other changes are merged on a green T1.
6. Never report a skipped, cancelled or not-run check as passed.
7. Agents do not edit `NEXT.md`, `VISION.md` or `CHANGELOG.md`, do not push to `main` and do not create tags.
8. A fix's PR names a test that fails on the old code and a negative case or a mutant the test kills (AC-R31.3).
   `ci-fast.yml` job `fix-has-test` (`scripts/check-fix-has-test.sh`) fails a PR that changes Rust source under
   `scad-modeler/rust/crates/*/src` without adding a `#[test]`; the label `no-behaviour-change` skips it. Whether the
   test fails on the old code is checked by the reviewer (`.github/pull_request_template.md`).
9. GPU work starts only with a profile of a real model showing a slow, parallel, memory-fitting CPU check and a
   measured speedup including transfer cost (AC-R32.3), and a GPU path may skip work only with a proven bound that no
   possible collision is dropped (AC-R32.1). Today there is no GPU code; the test
   `ac_ci_contracts.rs::no_gpu_code_path_exists_so_no_work_is_skipped_on_a_gpu` fails when a GPU crate, API or shader
   appears, so such a change cannot merge unreviewed.

## 4. When a scheduled run fails

| Failure | Action |
| --- | --- |
| Compilation error, false PASS, wrong engineering result, security advisory | fix first; stop merging into the affected component until fixed |
| Failing unit test or fixture, macOS-only failure | issue in the backlog, assigned to a quality pass; unrelated work continues |
| Clippy warning, formatting | fixed in the next maintenance PR |
| Surviving or timed-out mutant | reported with each nonempty list in the weekly shard's job summary and added to the test backlog (R2 / H4 rules in `NEXT.md`); cargo-mutants 27.1.0 documents code 2 as “Found some mutants that were not covered by tests.” and code 3 as “Some tests timed out” ([exit codes](https://mutants.rs/exit-codes.html)) |
| Failed release verification | no release |

`last-verified` does not move while T3 is red.

## 5. Release

A tag `v*` runs `release.yml`: `ci-full.yml` and `ci-deps.yml` on the tagged commit, then a draft pre-release from
`CHANGELOG.md` and platform archives (binary version must match the tag; `check-links.sh`; SHA-256 file). When
bumping the checker version, update both `EXPECTED` in `install.sh` and `$Expected` in `install.ps1`; the
`scripts/test_install_expected_sync.sh` test checks that they match. A human publishes the draft. A stale or cancelled
run of another commit does not count.

## 6. Warm start (cache policy)

Measured on 5 December 2026: with a warm dependency cache, compilation is short (clippy 17 s, MSRV check 12 s on the
old full CI); most of the full matrix is test execution (fixture suite 470 s on Linux and 607 s on macOS, workspace tests
210–299 s, OCCT 335 s). The repository's Actions cache held 12 GB against GitHub's 10 GB limit, mostly ~500 MB entries
saved by pull-request runs, so `main`'s caches were evicted and PRs started cold.

- Every `Swatinem/rust-cache` step saves only on `main` (`save-if`). PRs restore `main`'s cache and save nothing.
- `ci-fast.yml` also runs on every push to `main` (not docs-only). That run refreshes the dependency cache the next PR
  restores, and tests the merged result.
- CI tools come as prebuilt binaries (`taiki-e/install-action`), not `cargo install`.
- A cache only saves build time. It never replaces running the tests on the exact commit.

## 7. Not adopted yet

- Self-hosted runners on the planned build machines: the repository is public, so runners must be isolated and must not
  run untrusted PRs; to be decided when the machines exist.
- Test sharding, `#[ignore]`-marked heavy tests: when T1 or T3 time is measured to need it.
- `sccache`: CI sets `MANIFOLD_CSG_NO_SCCACHE=1`; find out why before benchmarking sccache for the C++ build.
- Prebuilt Docker images (GHCR), cached OpenSCAD/BOSL2 downloads (28–49 s, scheduled runs only), shared remote
  compiler cache, speculative builds of `agent/*` branches: after the warm cache is measured on PRs.
- Fuzzing (`cargo-fuzz`, nightly Rust): optional local job, see H2 in `NEXT.md`.

## 8. Tests outside the merge gate

`ci-fast.yml` runs the workspace tests with `cargo-nextest` (profile `ci` in `scad-modeler/rust/.config/nextest.toml`:
no fail-fast, no retries, so a flaky test fails instead of being hidden) and the doc tests with `cargo test --doc`, which
nextest does not run (the `compile_fail` guard in `scad-core/src/frame.rs` is one). The profile's `default-filter` leaves
out the tests below; they run in `ci-nightly.yml` (profile `heavy`, same list) and in `ci-full.yml` (`cargo test
--workspace`, which ignores nextest filters), which also runs on every push to `main`. To run them locally: `cargo nextest run --release --profile heavy`.

| Test (`scad-checks` unless named) | Time on a GitHub runner (PR #38) | Fast FAIL-path test kept in the gate |
| --- | --- | --- |
| `printability::tests::restricted_drain_rejects_two_mm_vent_and_accepts_four_mm_control` | 225 s | `printability::tests::restricted_drain_detects_unreachable_core_and_accepts_open_convex_volume` (sealed cavity is trapped), `upstream_diagnostics_cli::printability_narrow_drain_process_controls_match_upstream_p80` |
| `printability::tests::restricted_drain_finds_thin_cavity_behind_pinhole_but_not_open_groove` | 31 s | same |
| `printability::tests::restricted_drain_never_passes_vents_under_three_and_a_half_mm` | 29 s | same |
| fixture `printability_small_vent` (`SLOW` file; ci-fast sets `SCAD_FIXTURE_SKIP_SLOW=1`) | 627 s (PR #53; drain inside/outside classification) | fixture `printability_drain_resolution` |
| `fasteners::tests::submillimetre_hole_samples_remain_distinct_under_large_plate` | 126 s (run 49109731184) | `fasteners::tests::small_holes_under_large_plate_are_found` |
| `scad-check` `validate_cli::since_plan_never_misses_changed_gear_reduction_checks` | 323 s (run 49109731184) | none: no fast test of `validate --since`. Exception: it gates every push to `main` (`ci-full.yml`) instead of each PR. Run it locally before merging a change to the `--since` planner |
| `scad-check` `validate_cli::warm_gear_reduction_reuses_assembly_verdicts_and_preserves_records` | 152 s (run 49109731184) | `validate_cli::validate_reuses_render_and_per_checker_verdict_caches`, `validate::render_cache_tests::assembly_verdict_key_changes_for_declarations_mesh_bytes_and_version` |
| `scad-check` `validate_cli::motion_sweep_cache_misses_when_the_resolved_bosl2_changes` | 107 s (run 49109731184) | `validate::render_cache_tests::bosl2_identity_tracks_resolved_library_files_and_openscadpath` |
| `scad-check` `fea_gmsh::plate_hole_tension_benchmark_passes_and_wrong_reference_fails` | 266 s (run 49109731184) | `fea_gmsh::cantilever_analytic_benchmark_gates_measured_mesh_series`, `fea_gmsh::nafems_le1_load_resultant_and_stress_benchmark` |
| `scad-check` `fea_gmsh::thick_cylinder_pressure_benchmark_probes_inner_and_outer_surfaces` | 124 s (run 49109731184) | same |

A change to the restricted-drain voxel route (`printability.rs`) can turn a FAIL into a PASS, so rule 5 of §3 applies:
run `cargo nextest run --release --profile heavy` locally before merging it. Add a test here only with its measured
time, and keep one fast test of the same checker that exercises the FAIL path in the gate.
