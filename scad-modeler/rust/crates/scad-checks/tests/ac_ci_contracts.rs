//! CI, benchmark and process contracts for AC-R4, R23, R31.2, R31.3, R32.1, R32.3, R6.2 and R10.2.
//! Each contract is checked on the real file and on a mutated copy that must be rejected.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use serde_norway::Value;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(repo_root().join(path)).unwrap()
}

/// `run:` text of the steps of `job` on `runner` that also run on `event` (step `if` not excluding it),
/// or None when the job is missing, on another runner or skipped for `event`.
fn job_runs_on_event(workflow: &Value, job: &str, runner: &str, event: &str) -> Option<String> {
    let job = workflow.get("jobs")?.get(job)?;
    let runs_for = |step_or_job: &Value| match step_or_job.get("if").and_then(Value::as_str) {
        None => true,
        // "push" is a push to main; "tag" is the tag push that release.yml calls this workflow for.
        Some("github.event_name != 'push'") => event != "push" && event != "tag",
        Some(SKIP_ON_MAIN_PUSH) => event != "push",
        Some(_) => false, // unknown conditions are not counted as running
    };
    if job.get("runs-on")?.as_str()? != runner || !runs_for(job) {
        return None;
    }
    let steps = job.get("steps")?.as_sequence()?;
    Some(
        steps
            .iter()
            .filter(|step| runs_for(step) && step.get("continue-on-error").is_none())
            .filter_map(|step| step.get("run").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// Jobs and steps that are skipped on a push to main must still run when release.yml calls ci-full on a tag.
const SKIP_ON_MAIN_PUSH: &str = "github.event_name != 'push' || github.ref_type == 'tag'";

/// Names of ci-full jobs and steps whose `if` skips them on the release tag push.
fn skipped_on_release_tag(workflow_text: &str) -> Vec<String> {
    let workflow: Value = serde_norway::from_str(workflow_text).unwrap();
    let excluded = |node: &Value| match node.get("if").and_then(Value::as_str) {
        None | Some(SKIP_ON_MAIN_PUSH) => false,
        Some(_) => true,
    };
    let mut skipped = Vec::new();
    for (name, job) in workflow["jobs"].as_mapping().unwrap() {
        let name = name.as_str().unwrap();
        if name == "mark-verified" {
            continue; // moves the last-verified tag on scheduled main runs only
        }
        if excluded(job) {
            skipped.push(name.to_string());
        }
        for step in job
            .get("steps")
            .and_then(Value::as_sequence)
            .into_iter()
            .flatten()
        {
            if excluded(step) {
                skipped.push(format!(
                    "{name}: {}",
                    step.get("name").and_then(Value::as_str).unwrap_or("?")
                ));
            }
        }
    }
    skipped
}

#[test]
fn release_tag_runs_every_full_ci_job_and_step() {
    let workflow = read(".github/workflows/ci-full.yml");
    assert_eq!(skipped_on_release_tag(&workflow), Vec::<String>::new());
    // The condition before this fix skipped macOS, lint and the heavy Linux steps on the tag push too.
    let old = workflow.replace(SKIP_ON_MAIN_PUSH, "github.event_name != 'push'");
    assert!(skipped_on_release_tag(&old).contains(&"macos".to_string()));
    let release = read(".github/workflows/release.yml");
    assert!(release.contains("uses: ./.github/workflows/ci-full.yml"));
    assert!(release.contains("tags: [\"v*\"]"));
}

fn triggers(workflow: &Value) -> Option<&Value> {
    workflow.get("on")
}

fn block<'a>(script: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = script.find(start)? + start.len();
    let len = script[from..].find(end)?;
    Some(&script[from..from + len])
}

/// AC-R4.1: designs of the variant gate, each with a distinct seeded value and at least one
/// failing variant in CASES, and a source project on disk. Returns the design names.
fn reference_designs(run_sh: &str, root: &Path) -> Vec<String> {
    let Some(gate_loop) = block(
        run_sh,
        "\nfor project in ",
        "; do\n    [ -z \"$ONLY\" ] || [ \"${ONLY%%/*}\" = \"$project\" ]",
    ) else {
        return Vec::new();
    };
    let (Some(params), Some(cases)) = (
        block(run_sh, "gate_param() {", "\n}"),
        block(run_sh, "\nCASES='", "\n'"),
    ) else {
        return Vec::new();
    };
    gate_loop
        .split_whitespace()
        .filter(|design| {
            let seeded = params.lines().any(|line| {
                let Some((names, rest)) = line.trim().split_once(") echo '") else {
                    return false;
                };
                let spec: Vec<_> = rest.trim_end_matches("' ;;").split('|').collect();
                names.split('|').any(|name| name == *design)
                    && spec.len() == 3
                    && spec[1] != spec[2]
            });
            let failing_variant = cases.lines().any(|case| {
                let fields: Vec<_> = case.split('|').collect();
                fields.len() == 6
                    && fields[0].starts_with(&format!("{design}/"))
                    && !fields[0].ends_with("/ok")
                    && fields[4].contains("=FAIL")
            });
            let source = if *design == "gear" {
                root.join("scad-modeler/examples/gear_reduction")
            } else {
                root.join("bench/reference").join(design)
            };
            seeded && failing_variant && source.is_dir()
        })
        .map(str::to_owned)
        .collect()
}

/// AC-R4.2/R4.3/R23.1/R23.2: the gate fails the script unless each design's clean control is
/// approved and its seeded violation rejected, and the script reports approval rate and median time.
fn reference_gate_fails_on_accepted_violation_and_reports(run_sh: &str) -> bool {
    run_sh.contains(
        "if [ \"$rc\" -eq 0 ] && [ \"${pass:-}\" = 1 ] && [ \"${rejected:-}\" = 1 ] && [ \"${total:-}\" = 2 ]; then",
    ) && run_sh.contains("        bad=$((bad + 1)); printf 'DIFF  gate ")
        && run_sh.trim_end().ends_with("[ \"$cases\" -gt 0 ] && [ \"$bad\" -eq 0 ]")
        && run_sh.contains("approval rate %s%%; median variant wall time %s s")
        && run_sh.contains("Approval rate: %s%%")
        && run_sh.contains("Median variant wall time: %s s")
        && run_sh.contains(">>\"$GITHUB_STEP_SUMMARY\"")
}

/// AC-R23.1/R45.2: Full CI runs the Rust integration test that executes the reference loop with tools required.
fn full_ci_runs_reference_loop(workflow_text: &str) -> bool {
    let Ok(workflow) = serde_norway::from_str::<Value>(workflow_text) else {
        return false;
    };
    let scheduled = triggers(&workflow)
        .is_some_and(|on| on.get("schedule").is_some() && on.get("workflow_call").is_some());
    let rust = workflow
        .get("jobs")
        .and_then(|jobs| jobs.get("rust"))
        .and_then(|job| Some((job.get("env")?, job.get("steps")?.as_sequence()?)));
    let Some((env, steps)) = rust else {
        return false;
    };
    let requires_tools = env.get("SCAD_TEST_REQUIRE_TOOLS").and_then(Value::as_str) == Some("1");
    let tests_run = steps.iter().any(|step| {
        step.get("run").and_then(Value::as_str).is_some_and(|run| {
            run.contains("cargo test --workspace --release") && !run.contains("||")
        }) && step.get("continue-on-error").is_none()
    });
    let integration = read("scad-modeler/rust/crates/scad-check/tests/reference_bench.rs");
    scheduled
        && requires_tools
        && tests_run
        && integration.contains("full_reference_loop_catches_every_defect_and_keeps_clean_controls")
        && integration.contains("bench/reference/run.sh")
}

#[test]
fn reference_loop_benchmark_lists_five_seeded_designs_and_full_ci_gates_it() {
    let root = repo_root();
    let run_sh = read("bench/reference/run.sh");
    let workflow = read(".github/workflows/ci-full.yml");

    let designs = reference_designs(&run_sh, &root);
    assert!(designs.len() >= 5, "reference designs: {designs:?}");
    assert!(reference_gate_fails_on_accepted_violation_and_reports(
        &run_sh
    ));
    assert!(full_ci_runs_reference_loop(&workflow));

    // Negative cases: a dropped design, a seeded value equal to its control, a gate that ignores
    // rejections, a script that exits 0 after a mismatch, and CI steps that cannot fail the job.
    assert!(
        reference_designs(
            &run_sh.replace(
                "for project in plate enclosure gear fit_small fit_large; do",
                "for project in plate enclosure gear fit_small; do"
            ),
            &root
        )
        .len()
            < 5
    );
    assert!(
        reference_designs(
            &run_sh.replace(
                "plate) echo 'plate_t|4|3' ;;",
                "plate) echo 'plate_t|4|4' ;;"
            ),
            &root
        )
        .len()
            < 5
    );
    assert!(!reference_gate_fails_on_accepted_violation_and_reports(
        &run_sh.replace(" && [ \"${rejected:-}\" = 1 ]", "")
    ));
    assert!(!reference_gate_fails_on_accepted_violation_and_reports(
        &format!("{run_sh}exit 0\n")
    ));
    assert!(!full_ci_runs_reference_loop(&workflow.replace(
        "run: cargo test --workspace --release --locked --manifest-path scad-modeler/rust/Cargo.toml",
        "continue-on-error: true\n        run: cargo test --workspace --release --locked --manifest-path scad-modeler/rust/Cargo.toml"
    )));
    assert!(!full_ci_runs_reference_loop(&workflow.replace(
        "run: cargo test --workspace --release --locked --manifest-path scad-modeler/rust/Cargo.toml",
        "run: cargo test --workspace --release --locked --manifest-path scad-modeler/rust/Cargo.toml || true"
    )));
    assert!(!full_ci_runs_reference_loop(
        &workflow.replace("  schedule:\n", "  disabled_schedule:\n")
    ));
}

fn release_tag_requires_windows_verification(release: &str, full: &str) -> bool {
    let Ok(release) = serde_norway::from_str::<Value>(release) else {
        return false;
    };
    let Ok(full) = serde_norway::from_str::<Value>(full) else {
        return false;
    };
    let Some(jobs) = release.get("jobs").and_then(Value::as_mapping) else {
        return false;
    };
    let Some(verify) = jobs.get(Value::String("verify".into())) else {
        return false;
    };
    let Some(draft) = jobs.get(Value::String("draft".into())) else {
        return false;
    };
    let Some(build) = jobs.get(Value::String("build".into())) else {
        return false;
    };
    let needs_contains = |job: &Value, required: &str| match job.get("needs") {
        Some(Value::String(value)) => value == required,
        Some(Value::Sequence(values)) => {
            values.iter().any(|value| value.as_str() == Some(required))
        }
        _ => false,
    };
    let windows = full.get("jobs").and_then(|jobs| jobs.get("windows"));
    let has_commands = windows
        .and_then(|job| job.get("steps"))
        .and_then(Value::as_sequence)
        .is_some_and(|steps| {
            let runs = steps
                .iter()
                .map(|step| {
                    format!(
                        "{} {}",
                        step.get("name").and_then(Value::as_str).unwrap_or(""),
                        step.get("run").and_then(Value::as_str).unwrap_or("")
                    )
                })
                .collect::<String>();
            runs.contains("cargo clippy --workspace")
                && runs.contains("cargo test --workspace")
                && runs.contains("scripts/package-release.sh")
                && runs.contains("Install the zip with install.ps1")
        });
    let tag_only = release.get("on").or_else(|| release.get("\"on\""));
    let tag_only =
        tag_only.is_some_and(|on| on.get("push").and_then(|push| push.get("tags")).is_some());
    tag_only
        && needs_contains(draft, "verify")
        && needs_contains(build, "draft")
        && verify.get("uses").and_then(Value::as_str) == Some("./.github/workflows/ci-full.yml")
        && full
            .get("jobs")
            .and_then(|jobs| jobs.get("windows"))
            .is_some()
        && has_commands
}

#[test]
fn release_tag_publishing_is_gated_by_the_windows_job() {
    let release = read(".github/workflows/release.yml");
    let full = read(".github/workflows/ci-full.yml");
    assert!(
        release_tag_requires_windows_verification(&release, &full),
        "release tag dependency chain does not require the Windows Clippy, tests and zip install smoke test"
    );
    let without_edge = release.replace("needs: [verify, deps]", "needs: [deps]");
    assert!(
        !release_tag_requires_windows_verification(&without_edge, &full),
        "negative case accepted a release path with the verify edge removed"
    );
    let without_windows = full.replace("  windows:\n", "  windows_removed:\n");
    assert!(
        !release_tag_requires_windows_verification(&release, &without_windows),
        "negative case accepted a missing Windows job"
    );
}

/// AC-R31.2: a push to main runs fmt --check, workspace clippy -D warnings, release tests and the
/// shell fixtures on each named runner.
fn merge_to_main_runs_required_checks(workflow_text: &str, jobs: &[(&str, &str)]) -> bool {
    let Ok(workflow) = serde_norway::from_str::<Value>(workflow_text) else {
        return false;
    };
    let on_push_to_main = triggers(&workflow)
        .and_then(|on| on.get("push"))
        .and_then(|push| push.get("branches"))
        .and_then(Value::as_sequence)
        .is_some_and(|branches| branches.iter().any(|b| b.as_str() == Some("main")));
    on_push_to_main
        && jobs.iter().all(|(job, runner)| {
            job_runs_on_event(&workflow, job, runner, "push").is_some_and(|runs| {
                runs.contains("cargo fmt --all --check")
                    && runs.contains("cargo clippy --workspace --all-targets")
                    && runs.contains("-- -D warnings")
                    && runs.contains("cargo test --workspace --release")
                    && runs.contains("scad-modeler/tests/run_all.sh")
            })
        })
}

#[test]
fn merge_to_main_runs_fmt_clippy_release_tests_and_fixtures_on_linux() {
    let workflow = read(".github/workflows/ci-full.yml");
    let linux = [("rust", "ubuntu-latest")];
    assert!(merge_to_main_runs_required_checks(&workflow, &linux));
    // AC-R31.2 (reworded): macOS runs on the Mon/Wed/Fri schedule and on every release tag, not per merge.
    assert!(!merge_to_main_runs_required_checks(
        &workflow,
        &[("macos", "macos-latest")]
    ));
    assert!(!merge_to_main_runs_required_checks(
        &workflow.replace(
            "      - name: Run Clippy gates\n        run: cargo clippy --workspace --all-targets --release",
            "      - name: Run Clippy gates\n        if: github.event_name != 'push' || github.ref_type == 'tag'\n        run: cargo clippy --workspace --all-targets --release"
        ),
        &linux
    ));
    assert!(!merge_to_main_runs_required_checks(
        &workflow.replace("branches: [main]", "branches: [release]"),
        &linux
    ));
}

/// AC-R32.1: no GPU code path exists, so no work is skipped on a GPU. Any GPU crate, API path or
/// shader file makes this fail, and the change then needs the R32.1 bound and the R32.3 profile.
fn gpu_code_paths(lock: &str, files: &[(&str, &str)]) -> Vec<String> {
    const CRATES: &[&str] = &[
        "wgpu",
        "wgpu-core",
        "wgpu-hal",
        "naga",
        "metal",
        "ash",
        "vulkano",
        "cudarc",
        "cust",
        "rustacuda",
        "ocl",
        "opencl3",
        "cubecl",
        "glow",
        "objc2-metal",
    ];
    const API: &[&str] = &[
        "wgpu::",
        "metal::",
        "ash::vk",
        "vulkano::",
        "cudarc::",
        "cust::",
        "ocl::",
        "opencl3::",
        "cubecl::",
        "glow::",
    ];
    const SHADERS: &[&str] = &[
        ".wgsl", ".cu", ".cuh", ".metal", ".cl", ".spv", ".glsl", ".hlsl", ".comp",
    ];
    let mut found: Vec<String> = match toml::from_str::<toml::Value>(lock) {
        Ok(lock) => lock
            .get("package")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|package| package.get("name").and_then(toml::Value::as_str))
            .filter(|name| CRATES.contains(name))
            .map(|name| format!("crate {name}"))
            .collect(),
        Err(_) => vec!["unreadable Cargo.lock".to_owned()],
    };
    for (path, source) in files {
        if SHADERS.iter().any(|ext| path.ends_with(ext)) {
            found.push(format!("shader {path}"));
        }
        if path.ends_with(".rs") {
            found.extend(
                API.iter()
                    .filter(|api| source.contains(*api))
                    .map(|api| format!("{path} uses {api}")),
            );
        }
    }
    found
}

#[test]
fn no_gpu_code_path_exists_so_no_work_is_skipped_on_a_gpu() {
    let root = repo_root();
    let lock = read("scad-modeler/rust/Cargo.lock");
    let output = Command::new("git")
        .args(["ls-files"])
        .current_dir(&root)
        .output()
        .expect("git ls-files");
    assert!(output.status.success());
    let tracked = String::from_utf8(output.stdout).unwrap();
    let files: Vec<(String, String)> = tracked
        .lines()
        .filter(|path| path.starts_with("scad-modeler/") || path.starts_with("bench/"))
        .map(|path| {
            let source = if path.ends_with(".rs") {
                std::fs::read_to_string(root.join(path)).unwrap_or_default()
            } else {
                String::new()
            };
            (path.to_owned(), source)
        })
        .collect();
    let borrowed: Vec<_> = files
        .iter()
        .map(|(p, s)| (p.as_str(), s.as_str()))
        .collect();
    // This file names the GPU APIs it rejects.
    let borrowed: Vec<_> = borrowed
        .into_iter()
        .filter(|(path, _)| !path.ends_with("tests/ac_ci_contracts.rs"))
        .collect();
    assert_eq!(gpu_code_paths(&lock, &borrowed), Vec::<String>::new());

    assert!(
        !gpu_code_paths(
            &lock.replace("name = \"scad-core\"", "name = \"metal\""),
            &borrowed
        )
        .is_empty()
    );
    assert!(
        !gpu_code_paths(
            &lock,
            &[("src/broad.rs", "let d = wgpu::Instance::default();")]
        )
        .is_empty()
    );
    assert!(!gpu_code_paths(&lock, &[("kernels/aabb.wgsl", "")]).is_empty());
    assert!(gpu_code_paths(&lock, &[("src/cpu.rs", "let hash = metadata::read();")]).is_empty());
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scad-ac-ci-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// AC-R31.3: scripts/check-fix-has-test.sh rejects a source change without a new #[test].
#[test]
fn fix_without_a_new_test_is_rejected_and_pr_template_asks_for_failing_test_and_negative_case() {
    let script = repo_root().join("scripts/check-fix-has-test.sh");
    let dir = scratch("fix");
    let src = dir.join("scad-modeler/rust/crates/demo/src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("lib.rs"), "pub fn limit() -> f64 { 1.0 }\n").unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "base"]);
    let check = || {
        Command::new("sh")
            .arg(&script)
            .arg("main")
            .current_dir(&dir)
            .output()
            .unwrap()
            .status
            .code()
    };

    std::fs::write(dir.join("README.md"), "docs only\n").unwrap();
    git(&dir, &["checkout", "-q", "-b", "fix"]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "docs"]);
    assert_eq!(check(), Some(0), "docs-only change");

    std::fs::write(src.join("lib.rs"), "pub fn limit() -> f64 { 2.0 }\n").unwrap();
    git(&dir, &["commit", "-q", "-am", "fix without test"]);
    assert_eq!(check(), Some(1), "source change without #[test]");

    std::fs::write(
        src.join("lib.rs"),
        "pub fn limit() -> f64 { 2.0 }\n#[cfg(test)]\nmod t {\n    #[test]\n    fn limit_is_two() { assert_eq!(super::limit(), 2.0); }\n}\n",
    )
    .unwrap();
    git(&dir, &["commit", "-q", "-am", "add test"]);
    assert_eq!(check(), Some(0), "source change with #[test]");
    let _ = std::fs::remove_dir_all(&dir);

    let template = read(".github/pull_request_template.md");
    assert!(pr_template_asks_for_evidence(&template));
    assert!(!pr_template_asks_for_evidence(
        &template.replace("negative case", "example")
    ));
}

/// AC-R31.3 and AC-R32.3 review checklist items.
fn pr_template_asks_for_evidence(template: &str) -> bool {
    template.contains("fails on the old code")
        && template.contains("negative case")
        && template.contains("mutant")
        && template.contains("GPU")
        && template.contains("profile of a real model")
        && template.contains("transfer")
}

/// AC-R6.2/R10.2: bench/h4_repro.sh compares two mutant runs list by list, ignoring order.
#[test]
fn mutant_repro_compare_accepts_same_lists_and_rejects_a_moved_mutant() {
    let script = repo_root().join("bench/h4_repro.sh");
    let dir = scratch("repro");
    for (run, caught, missed) in [
        ("a", "m1\nm2\n", "m3\n"),
        ("b", "m2\nm1\n", "m3\n"),
        ("c", "m1\n", "m2\nm3\n"),
    ] {
        let out = dir.join(run).join("mutants.out");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("caught.txt"), caught).unwrap();
        std::fs::write(out.join("missed.txt"), missed).unwrap();
    }
    let compare = |a: &str, b: &str| {
        Command::new("sh")
            .arg(&script)
            .args(["--compare"])
            .arg(dir.join(a))
            .arg(dir.join(b))
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(compare("a", "b"), Some(0));
    assert_eq!(compare("a", "c"), Some(1));
    assert_eq!(compare("a", "missing"), Some(4));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A fixture runner must choose a writable platform temporary directory when Cargo has no target dir.
#[test]
fn declarations_unparsed_runner_uses_portable_scratch_and_fails_closed() {
    let script = read("scad-modeler/tests/fixtures/declarations_unparsed/run_test.sh");
    let portable = |script: &str| {
        script.contains("${CARGO_TARGET_DIR:-${TMPDIR:-/tmp}}/178")
            && script.contains("mkdir -p \"$scratch_root\" || exit 1")
            && script
                .contains("mktemp -d \"$scratch_root/declarations-unparsed.XXXXXX\") || exit 1")
            && !script.contains("/private/tmp")
    };
    assert!(
        portable(&script),
        "fixture runner must work when CARGO_TARGET_DIR is unset on Linux"
    );

    let old_macos_only_fallback = script.replace(
        "${CARGO_TARGET_DIR:-${TMPDIR:-/tmp}}/178",
        "${CARGO_TARGET_DIR:-/private/tmp}/178",
    );
    assert!(!portable(&old_macos_only_fallback));
}
