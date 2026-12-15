## What and why

## Evidence

- [ ] Fix (AC-R31.3): a test that fails on the old code (name it), and a negative case or a mutant that the test
      kills. CI job `fix-has-test` rejects a Rust source change with no new `#[test]`; label the PR
      `no-behaviour-change` only when no behaviour changes.
- [ ] GPU work (AC-R32.1, AC-R32.3): a proposal carries a profile of a real model showing a slow, parallel,
      memory-fitting CPU check and a measured speedup including transfer cost; any GPU skip has a proven bound
      that no possible collision is dropped. Not applicable while there is no GPU code
      (`ac_ci_contracts.rs::no_gpu_code_path_exists_so_no_work_is_skipped_on_a_gpu` fails when one appears).
