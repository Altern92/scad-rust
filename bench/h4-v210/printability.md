# Printability survivors (R38.1)

Run: Mac mini, main `ab2ff99`, cargo-mutants `27.1.0`, `h4_mutants.sh` + `h4_rerun_missed.sh`.

| File | Caught / missed / unviable / timeout | Existing suite | New tests | Equivalent | Open |
|---|---:|---:|---:|---:|---:|
| `printability.rs` | 47 / 64 / 1 / 0 | 0 | 0 | 64 | 0 |

| Mutant (ab2ff99 line:col) | Status |
|---|---|
| 336:85 build-volume `+` → `-` | stricter: reduces the accepted epsilon and can add a failure only |
| 393:25 `*` → `+` or `/`; 393:31 `/` → `%` or `*`; 394:22 `-` → `+` or `/` | report-only: changes printed overhang percentage or angle, not verdict selection |
| 404:23 small-region `>` → `==`, `<`, or `>=`; 429:26 arcs `>` → `==`, `<`, or `>=` | report-only: changes advisory text only |
| 440:5 `report_knife_edges` → `()`; 456:61 delete clamp `-`; 457:27 angle `-` → `+` or `/`; 458:18/25/55 edge predicates | report-only: knife-edge output is a warning and never enters verdict selection |
| 481:5 `report_bed_contact` → `()`; 487:33/46/52/76/79; 494:34; 495:23; 496:52; 497:32/48; 501:31; 515:12/17; 517:8; 522:37/43/52 | report-only: changes the bed-contact advisory line only |
| 659:20 sampled `>` → `>=` | boundary, stricter: at exact limit it changes INCONCLUSIVE to FAIL, never PASS |
| 661:27 upper-bound `>` → `>=` | boundary, stricter: at exact limit it changes PASS to INCONCLUSIVE |
| 738:65 count `>` → `==` or `>=` | boundary: differs only at exactly 20,000,000 vertex-face operations; `>=` takes the conservative drain path there |
| 755:24/42/66/84 convexity predicates `>`/`<` → `>=`/`<=` | boundary, stricter: only changes whether the drain check is used at exact zero volume or exact face-distance tolerance |
| 1251:9 remove `profile` from the options update | dead code: the local `profile` is used directly for checks; the updated options field is never read again |

No survivor can turn a FAIL or INCONCLUSIVE into PASS. No new test or production change was needed. `git checkout -- crates` was denied because the worktree `.git` index is read-only; the applied representative mutant diffs were reversed with their matching diffs. The final focused library test target and workspace clippy/format checks are listed in the run report.

Validation: `cargo fmt --all`; workspace clippy with `-D warnings`; `cargo test --release -p scad-checks --lib printability::` (42 passed, 1 ignored).
