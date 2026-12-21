//! Source-tree contracts linked to repository and CI acceptance criteria.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::{path::Path, process::Command};

#[path = "../../../../../bench/external/mesh_facts.rs"]
mod mesh_facts;

fn repo_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

fn git_files(pattern: &str) -> Vec<String> {
    let output = Command::new("git")
        .args(["ls-files", pattern])
        .current_dir(repo_root())
        .output()
        .expect("git ls-files");
    assert!(output.status.success());
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn raw_float_reads_outside_num(path: &str, source: &str) -> bool {
    path.ends_with(".rs") && !path.ends_with("scad-core/src/num.rs") && source.contains("as_f64")
}

fn is_python_path(path: &str) -> bool {
    path.ends_with(".py")
}

fn workflow_job_runs(workflow: &serde_norway::Value, job: &str, runner: &str) -> Option<String> {
    let jobs = workflow.get("jobs")?.as_mapping()?;
    let job = jobs.get(serde_norway::Value::String(job.to_owned()))?;
    if job.get("runs-on")?.as_str()? != runner {
        return None;
    }
    let steps = job.get("steps")?.as_sequence()?;
    Some(
        steps
            .iter()
            .filter_map(|step| step.get("run").and_then(serde_norway::Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn full_ci_commands_cover_linux_and_macos(workflow_text: &str) -> bool {
    let Ok(workflow) = serde_norway::from_str::<serde_norway::Value>(workflow_text) else {
        return false;
    };
    [("rust", "ubuntu-latest"), ("macos", "macos-latest")]
        .into_iter()
        .all(|(job, runner)| {
            workflow_job_runs(&workflow, job, runner).is_some_and(|runs| {
                runs.contains("cargo fmt")
                    && runs.contains("--check")
                    && runs.contains("cargo clippy")
                    && runs.contains("--workspace")
                    && runs.contains("--all-targets")
                    && runs.contains("-D warnings")
                    && runs.contains("cargo test --workspace --release")
                    && runs.contains("scad-modeler/tests/run_all.sh")
            })
        })
}

fn full_ci_requires_validator_container_test(workflow_text: &str) -> bool {
    let Ok(workflow) = serde_norway::from_str::<serde_norway::Value>(workflow_text) else {
        return false;
    };
    workflow
        .get("jobs")
        .and_then(|jobs| jobs.get("rust"))
        .and_then(|job| job.get("steps"))
        .and_then(serde_norway::Value::as_sequence)
        .is_some_and(|steps| {
            steps.iter().any(|step| {
                step.get("name").and_then(serde_norway::Value::as_str)
                    == Some("Run validator container isolation test")
                    && step
                        .get("run")
                        .and_then(serde_norway::Value::as_str)
                        .is_some_and(|run| {
                            run.contains("validator_container_enforces_runtime_isolation")
                        })
                    && step
                        .get("env")
                        .and_then(|env| env.get("SCAD_TEST_REQUIRE_TOOLS"))
                        .and_then(serde_norway::Value::as_str)
                        == Some("1")
            })
        })
}

fn no_gpu_crates_and_no_unaccounted_f32(lock: &str, sources: &[(&str, &str)]) -> bool {
    let Ok(lock) = toml::from_str::<toml::Value>(lock) else {
        return false;
    };
    let forbidden = [
        "wgpu",
        "cuda",
        "opencl",
        "vulkano",
        "ocl",
        "rustacuda",
        "cudarc",
    ];
    if lock
        .get("package")
        .and_then(toml::Value::as_array)
        .is_none_or(|packages| {
            packages.iter().any(|package| {
                package
                    .get("name")
                    .and_then(toml::Value::as_str)
                    .is_some_and(|name| {
                        forbidden.iter().any(|crate_name| name.contains(crate_name))
                    })
            })
        })
    {
        return false;
    }

    // STL f32 values are widened to f64 on input; assembly_sequence's f32 is confined to test
    // fixture writers.
    const F32_ALLOWLIST: &[&str] = &[
        "assembly_sequence.rs",
        "check_joint_graph.rs",
        "metrology/scan.rs",
        "stl_extent.rs",
    ];
    sources.iter().all(|(path, source)| {
        !source.contains("f32") || F32_ALLOWLIST.iter().any(|allowed| path.ends_with(allowed))
    })
}

fn no_manifold_f32_api(sources: &[(&str, &str)]) -> bool {
    sources.iter().all(|(path, source)| {
        !path.starts_with("scad-modeler/rust/crates/scad-mesh/")
            || (!source.contains("from_mesh_f32") && !source.contains("to_mesh_f32"))
    })
}

fn cargo_deny_contract(deny: &str, workflow: &str) -> bool {
    let (Ok(deny), Ok(workflow)) = (
        toml::from_str::<toml::Value>(deny),
        serde_norway::from_str::<serde_norway::Value>(workflow),
    ) else {
        return false;
    };
    ["licenses", "advisories", "sources"]
        .iter()
        .all(|section| deny.get(section).is_some())
        && workflow
            .get("jobs")
            .and_then(|jobs| jobs.get("deny"))
            .and_then(|job| job.get("steps"))
            .and_then(serde_norway::Value::as_sequence)
            .is_some_and(|steps| {
                steps.iter().any(|step| {
                    let uses = step.get("uses").and_then(serde_norway::Value::as_str);
                    let arguments = step
                        .get("with")
                        .and_then(|with| with.get("command-arguments"))
                        .and_then(serde_norway::Value::as_str);
                    uses.is_some_and(|uses| uses.contains("cargo-deny-action"))
                        && step
                            .get("with")
                            .and_then(|with| with.get("command"))
                            .and_then(serde_norway::Value::as_str)
                            == Some("check")
                        && arguments.is_some_and(|args| {
                            ["licenses", "advisories", "sources"]
                                .iter()
                                .all(|check| args.split_whitespace().any(|arg| arg == *check))
                        })
                })
            })
}

fn validator_is_sandboxed(dockerfile: &str, runtime_dockerfile: &str, run_script: &str) -> bool {
    let runtime_stage = runtime_dockerfile
        .split("FROM runtime AS runner")
        .next()
        .unwrap_or(runtime_dockerfile);
    let compiler_packages = [
        "build-essential",
        "gcc",
        "g++",
        "clang",
        "rustc",
        "cargo",
        "cmake",
        "pkg-config",
        "make",
    ];
    !compiler_packages.iter().any(|package| {
        runtime_stage
            .split_whitespace()
            .any(|token| token == *package)
    }) && !runtime_stage.contains("rustup.sh")
        && dockerfile.contains("USER validator")
        && run_script.contains("--network none")
        && run_script.contains("--read-only")
        && run_script.contains("dst=/in,readonly")
}

fn fast_and_slow_ci_contract(fast: &str, full: &str, nightly: &str, nextest: &str) -> bool {
    let (Ok(_fast), Ok(_full), Ok(_nightly), Ok(nextest)) = (
        serde_norway::from_str::<serde_norway::Value>(fast),
        serde_norway::from_str::<serde_norway::Value>(full),
        serde_norway::from_str::<serde_norway::Value>(nightly),
        toml::from_str::<toml::Value>(nextest),
    ) else {
        return false;
    };
    let ci_filter = nextest
        .get("profile")
        .and_then(|profile| profile.get("ci"))
        .and_then(|ci| ci.get("default-filter"))
        .and_then(toml::Value::as_str);
    let heavy_filter = nextest
        .get("profile")
        .and_then(|profile| profile.get("heavy"))
        .and_then(|heavy| heavy.get("default-filter"))
        .and_then(toml::Value::as_str);
    let Some((ci_filter, heavy_filter)) = ci_filter.zip(heavy_filter) else {
        return false;
    };
    let drain_tests = [
        "restricted_drain_rejects_two_mm_vent_and_accepts_four_mm_control",
        "restricted_drain_never_passes_vents_under_three_and_a_half_mm",
        "restricted_drain_finds_thin_cavity_behind_pinhole_but_not_open_groove",
        "small_vent_warns_for_fdm_and_fails_for_sla_and_sls",
    ];
    let excluded = ci_filter
        .strip_prefix("not (")
        .and_then(|filter| filter.split_once("))").map(|(filter, _)| filter));
    let Some(excluded) = excluded else {
        return false;
    };
    fast.contains("cargo nextest run")
        && fast.contains("SCAD_FIXTURE_SKIP_SLOW")
        && excluded.starts_with("(package(scad-checks) & (")
        && drain_tests
            .iter()
            .all(|test| excluded.contains(test) && heavy_filter.contains(test))
        && heavy_filter
            .trim_start()
            .starts_with("(package(scad-checks)")
        && nightly.contains("--profile heavy")
        && full.contains("cargo test --workspace --release")
}

fn licence_inventory_covers(names: &[&str], inventory: &str) -> bool {
    names.iter().all(|name| {
        inventory.lines().any(|line| {
            line.starts_with('|')
                && line.contains(name)
                && [
                    "MIT",
                    "Apache-2.0",
                    "BSL-1.0",
                    "LGPL-2.1",
                    "GPL-2.0",
                    "GPL-2.0-or-later",
                    "AGPL-3.0",
                    "BSD-2-Clause",
                    "OS component",
                ]
                .iter()
                .any(|licence| line.contains(licence))
        })
    })
}

#[test]
fn licence_audit_lists_manifest_native_dependencies_and_external_programs() {
    let root = repo_root();
    let mesh_manifest =
        std::fs::read_to_string(root.join("scad-modeler/rust/crates/scad-mesh/Cargo.toml"))
            .unwrap();
    let check_manifest =
        std::fs::read_to_string(root.join("scad-modeler/rust/crates/scad-check/Cargo.toml"))
            .unwrap();
    let checks_manifest =
        std::fs::read_to_string(root.join("scad-modeler/rust/crates/scad-checks/Cargo.toml"))
            .unwrap();
    assert!(mesh_manifest.contains("manifold3d"));
    assert!(check_manifest.contains("occt = [") && check_manifest.contains("opencascade"));
    assert!(checks_manifest.contains("occt = [") && checks_manifest.contains("opencascade-sys"));
    let inventory = std::fs::read_to_string(root.join("docs/licences.md")).unwrap();
    let defaults = ["Manifold", "Clipper2", "oneTBB", "C++ standard library"];
    let occt = ["OpenCASCADE", "cxx bridge", "C++ standard library"];
    let tools = ["OpenSCAD", "Gmsh", "CalculiX"];
    assert!(
        licence_inventory_covers(&defaults, &inventory),
        "default native dependencies lack licence rows"
    );
    assert!(
        licence_inventory_covers(&occt, &inventory),
        "OCCT feature dependencies lack licence rows"
    );
    assert!(
        licence_inventory_covers(&tools, &inventory),
        "runtime tools lack licence rows"
    );
}

#[test]
fn licence_audit_rejects_an_extra_unlicensed_name() {
    let inventory = "| Manifold | static | Apache-2.0 ✓ |\n";
    assert!(licence_inventory_covers(&["Manifold"], inventory));
    assert!(!licence_inventory_covers(
        &["Manifold", "Injected unknown library"],
        inventory
    ));
}

fn native_rows_from_metadata(metadata: &serde_json::Value) -> Vec<String> {
    let active = metadata["resolve"]["nodes"]
        .as_array()
        .expect("resolved metadata nodes")
        .iter()
        .filter_map(|node| node["id"].as_str())
        .collect::<std::collections::HashSet<_>>();
    let packages = metadata["packages"].as_array().expect("metadata packages");
    packages
        .iter()
        .filter_map(|package| {
            if !package["id"].as_str().is_some_and(|id| active.contains(id)) {
                return None;
            }
            let name = package["name"].as_str()?;
            let links = package["links"].as_str();
            (links.is_some() || name.ends_with("-sys"))
                .then(|| name.to_owned())
                .filter(|name| {
                    !matches!(
                        name.as_str(),
                        "core-foundation-sys"
                            | "js-sys"
                            | "windows-sys"
                            | "rayon-core"
                            | "wasm-bindgen-shared"
                    )
                })
        })
        .collect()
}

#[cfg(unix)]
#[test]
fn validator_container_enforces_runtime_isolation() {
    // The validator image is built for linux/amd64 (x86_64 OpenSCAD AppImage); other hosts cannot build it natively.
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        println!("SKIP validator runtime test: the validator image is linux/amd64 only");
        return;
    }
    let runtime = std::env::var_os("DOCKER").unwrap_or_else(|| "docker".into());
    let probe = Command::new(&runtime)
        .args(["version", "--format", "{{.Server.Version}}"])
        .output();
    let available = probe.as_ref().is_ok_and(|out| {
        let banner = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        out.status.success() && !banner.trim().is_empty()
    });
    if !available {
        println!("SKIP validator runtime test: Docker-compatible runtime version unavailable");
        assert_ne!(std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(), Ok("1"));
        return;
    }
    let root = repo_root();
    let runtime_base = Command::new(&runtime)
        .current_dir(&root)
        .args([
            "build",
            "--target",
            "runtime",
            "-t",
            "scad-rust-validator-runtime",
            "-f",
            "scripts/linux-runner/Dockerfile",
            "-t",
            "scad-rust-validator-runtime",
            ".",
        ])
        .output()
        .expect("build validator runtime base image");
    assert!(
        runtime_base.status.success(),
        "validator runtime base image build failed:\n{}\n{}",
        String::from_utf8_lossy(&runtime_base.stdout),
        String::from_utf8_lossy(&runtime_base.stderr)
    );
    let image = format!("scad-rust-validator-test:{}", std::process::id());
    let build = Command::new(&runtime)
        .current_dir(&root)
        .args([
            "build",
            "--target",
            "validator",
            "-f",
            "scripts/validator/Dockerfile",
            "-t",
            &image,
            ".",
        ])
        .output()
        .expect("build validator image");
    assert!(
        build.status.success(),
        "validator image build failed:\n{}\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let project = root.join("scad-modeler/examples/minimal_fit");
    let mount = format!("{}:/in:ro", project.display());
    let command = "set -eu; test \"$(id -u)\" -ne 0; for c in cc gcc clang rustc; do if command -v \"$c\" >/dev/null 2>&1; then echo \"compiler present: $c\" >&2; exit 1; fi; done; if timeout 3 bash -c 'echo > /dev/tcp/1.1.1.1/80' >/dev/null 2>&1; then echo 'network connect succeeded' >&2; exit 1; fi; if touch /in/.validator-write-test 2>/dev/null; then echo 'project mount is writable' >&2; exit 1; fi; echo 'step: copy' >&2; mkdir -p /scratch/project/build; timeout -k 10 120 validator-copy-project /in /scratch/project; cd /scratch/project; head -c 32 /dev/urandom > /scratch/throwaway.key; chmod 600 /scratch/throwaway.key; echo 'step: validate' >&2; SCAD_RECEIPT_KEY=/scratch/throwaway.key timeout -k 10 900 xvfb-run -a scad-check validate --all";
    // Same isolation flags as scripts/validator/run.sh: host uid, uid-owned /scratch tmpfs.
    let id = |flag: &str| {
        let out = Command::new("id").arg(flag).output().expect("id");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let (uid, gid) = (id("-u"), id("-g"));
    let user = format!("{uid}:{gid}");
    let scratch = format!("/scratch:rw,noexec,nosuid,size=1g,uid={uid},gid={gid},mode=700");
    let run = Command::new(&runtime)
        .args([
            "run",
            "--rm",
            "--network",
            "none",
            "--read-only",
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges",
            "--pids-limit",
            "256",
            "--memory",
            "4g",
            "--cpus",
            "2",
            "--user",
            &user,
            "--env",
            "HOME=/scratch",
            "--workdir",
            "/scratch",
            "--tmpfs",
            "/tmp:rw,noexec,nosuid,size=64m,mode=1777",
            "--tmpfs",
            &scratch,
            "--volume",
            &mount,
            "--entrypoint",
            "/bin/bash",
            &image,
            "-c",
            command,
        ])
        .output()
        .expect("run validator isolation assertions");
    assert!(
        run.status.success(),
        "validator runtime assertions failed:\n{}\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn licence_audit_derives_native_dependencies_from_each_feature_set() {
    let manifest = repo_root().join("scad-modeler/rust/Cargo.toml");
    let inventory = std::fs::read_to_string(repo_root().join("docs/licences.md")).unwrap();
    for (label, feature_args) in [
        ("default", vec!["--no-default-features"]),
        ("occt", vec!["--all-features"]),
    ] {
        let output = Command::new("cargo")
            .args(["metadata", "--format-version", "1", "--manifest-path"])
            .arg(&manifest)
            .args(feature_args)
            .output()
            .expect("cargo metadata");
        assert!(
            output.status.success(),
            "cargo metadata {label}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let rows = native_rows_from_metadata(&metadata);
        assert!(
            !rows.is_empty(),
            "no native dependencies discovered for {label}"
        );
        for crate_name in rows {
            let documented = match crate_name.as_str() {
                "manifold-csg-sys" => "Manifold",
                "opencascade-sys" | "occt-sys" => "OpenCASCADE",
                "cxx" | "cxxbridge-macro" | "cxx-build" => "cxx bridge",
                "link-cplusplus" => "C++ standard library",
                "rayon-core" | "wasm-bindgen-shared" => continue,
                other => other,
            };
            assert!(
                licence_inventory_covers(&[documented], &inventory),
                "native dependency {crate_name} ({label}) lacks a licensed row"
            );
        }
    }
}

#[test]
fn cargo_deny_check_runs_when_installed_and_required() {
    let probe = Command::new("cargo").args(["deny", "--version"]).output();
    // `cargo deny` without cargo-deny fails but its help text names `cargo-deny`, so require success.
    let has_banner = probe.as_ref().is_ok_and(|out| {
        out.status.success() && {
            let banner = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            banner.contains("cargo-deny") || banner.contains("cargo deny")
        }
    });
    // Only ci-deps installs cargo-deny, so only it sets SCAD_TEST_REQUIRE_CARGO_DENY=1.
    if !has_banner {
        println!("SKIP cargo-deny check: cargo-deny version banner unavailable");
        assert_ne!(
            std::env::var("SCAD_TEST_REQUIRE_CARGO_DENY").as_deref(),
            Ok("1")
        );
        return;
    }
    let output = Command::new("cargo")
        .args([
            "deny",
            "--all-features",
            "--manifest-path",
            "scad-modeler/rust/Cargo.toml",
            "check",
            "licenses",
            "advisories",
            "sources",
        ])
        .current_dir(repo_root())
        .output()
        .expect("run cargo deny");
    let report = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if !output.status.success()
        && (report.contains("failed to fetch advisory database")
            || report.contains("Could not resolve host")
            || report.contains("temporary failure in name resolution"))
        && std::env::var("SCAD_TEST_REQUIRE_CARGO_DENY").as_deref() != Ok("1")
    {
        println!("SKIP cargo-deny advisory database unavailable: {report}");
        return;
    }
    assert!(
        output.status.success(),
        "cargo deny check licenses advisories sources failed (network/advisory DB errors are failures when tools are required):\n{report}"
    );
}

#[test]
fn tracked_repository_contains_no_python_files() {
    if !repo_root().join(".git").exists() {
        return;
    }
    let output = Command::new("git")
        .args(["ls-files", "*.py"])
        .current_dir(repo_root())
        .output();
    let output = output.expect("run git ls-files in the repository");
    assert!(output.status.success(), "git ls-files failed");
    let indexed: Vec<_> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|path| repo_root().join(path).exists())
        .map(str::to_owned)
        .collect();
    assert!(
        indexed.is_empty(),
        "tracked Python files still present: {indexed:?}"
    );
}

#[test]
fn python_file_scanner_detects_a_mutant() {
    assert!(is_python_path("bench/rogue.py"));
    assert!(!is_python_path("bench/allowed.rs"));
}

#[test]
fn no_raw_float_reads_outside_the_validated_number_module() {
    let offenders: Vec<_> = git_files("*.rs")
        .into_iter()
        .filter_map(|path| {
            if path.contains("/tests/") {
                return None;
            }
            let source = std::fs::read_to_string(repo_root().join(&path)).ok()?;
            raw_float_reads_outside_num(&path, &source).then_some(path)
        })
        .collect();
    assert!(offenders.is_empty(), "raw float reads: {offenders:?}");
}

#[test]
fn raw_float_reader_scanner_detects_a_mutant() {
    assert!(raw_float_reads_outside_num(
        "scad-modeler/rust/crates/example.rs",
        "let value = input.as_f64();"
    ));
    assert!(raw_float_reads_outside_num(
        "scad-modeler/rust/crates/example.rs",
        "let value = input.get(\"d\").and_then(Value::as_f64);"
    ));
    assert!(!raw_float_reads_outside_num(
        "scad-modeler/rust/crates/scad-core/src/num.rs",
        "let value = input.as_f64();"
    ));
}

#[test]
fn ci_full_configures_required_checks_on_linux_and_macos() {
    let path = repo_root().join(".github/workflows/ci-full.yml");
    let workflow = std::fs::read_to_string(path).unwrap();
    assert!(full_ci_commands_cover_linux_and_macos(&workflow));
    assert!(!full_ci_commands_cover_linux_and_macos(&workflow.replace(
        "cargo test --workspace --release",
        "cargo test --workspace"
    )));
}

#[test]
fn ci_full_requires_the_validator_container_runtime_test() {
    let path = repo_root().join(".github/workflows/ci-full.yml");
    let workflow = std::fs::read_to_string(path).unwrap();
    assert!(full_ci_requires_validator_container_test(&workflow));
    assert!(!full_ci_requires_validator_container_test(
        &workflow.replace(
            "validator_container_enforces_runtime_isolation",
            "missing_validator_container_test",
        )
    ));
}

#[test]
fn cpu_precision_contract_rejects_gpu_crates_and_new_f32_sources() {
    let root = repo_root();
    let lock = std::fs::read_to_string(root.join("scad-modeler/rust/Cargo.lock")).unwrap();
    let sources: Vec<_> = git_files("*.rs")
        .into_iter()
        .filter(|path| {
            path.starts_with("scad-modeler/rust/crates/scad-checks/src/")
                || path.starts_with("scad-modeler/rust/crates/scad-check/src/")
                || path.starts_with("scad-modeler/rust/crates/scad-mesh/src/")
        })
        .filter_map(|path| {
            let source = std::fs::read_to_string(root.join(&path)).ok()?;
            Some((path, source))
        })
        .collect();
    let borrowed: Vec<_> = sources
        .iter()
        .map(|(path, source)| (path.as_str(), source.as_str()))
        .collect();
    let verdict_sources: Vec<_> = borrowed
        .iter()
        .copied()
        .filter(|(path, _)| !path.starts_with("scad-modeler/rust/crates/scad-mesh/"))
        .collect();
    assert!(no_gpu_crates_and_no_unaccounted_f32(
        &lock,
        &verdict_sources
    ));
    assert!(no_manifold_f32_api(&borrowed));
    assert!(!no_gpu_crates_and_no_unaccounted_f32(
        &lock.replace("name = \"scad-core\"", "name = \"wgpu\""),
        &borrowed
    ));
    assert!(!no_gpu_crates_and_no_unaccounted_f32(
        &lock,
        &[("src/new_verdict.rs", "let limit: f32 = 1.0;")]
    ));
    assert!(!no_manifold_f32_api(&[(
        "scad-modeler/rust/crates/scad-mesh/src/boolean_cpp.rs",
        "Manifold::from_mesh_f32(&vertices, 3, &indices); result.to_mesh_f32();"
    )]));
}

#[test]
fn cargo_deny_config_and_ci_cover_all_three_checks() {
    let root = repo_root();
    let deny = std::fs::read_to_string(root.join("scad-modeler/rust/deny.toml")).unwrap();
    let workflow = std::fs::read_to_string(root.join(".github/workflows/ci-deps.yml")).unwrap();
    assert!(cargo_deny_contract(&deny, &workflow));
    assert!(!cargo_deny_contract(
        &deny,
        &workflow.replace("licenses advisories sources", "licenses advisories")
    ));
}

#[test]
fn validator_image_contract_has_runtime_isolation_and_no_compilers() {
    let root = repo_root();
    let dockerfile = std::fs::read_to_string(root.join("scripts/validator/Dockerfile")).unwrap();
    let runtime = std::fs::read_to_string(root.join("scripts/linux-runner/Dockerfile")).unwrap();
    let run_script = std::fs::read_to_string(root.join("scripts/validator/run.sh")).unwrap();
    assert!(validator_is_sandboxed(&dockerfile, &runtime, &run_script));
    assert!(!validator_is_sandboxed(
        &dockerfile,
        &runtime.replace(
            "FROM runtime AS runner",
            "RUN apt-get install gcc\nFROM runtime AS runner"
        ),
        &run_script
    ));
    assert!(!validator_is_sandboxed(
        &dockerfile,
        &runtime,
        &run_script.replace("--network none", "")
    ));
}

#[test]
fn ci_fast_excludes_slow_drain_tests_and_full_ci_runs_them() {
    let root = repo_root();
    let fast = std::fs::read_to_string(root.join(".github/workflows/ci-fast.yml")).unwrap();
    let full = std::fs::read_to_string(root.join(".github/workflows/ci-full.yml")).unwrap();
    let nightly = std::fs::read_to_string(root.join(".github/workflows/ci-nightly.yml")).unwrap();
    let nextest =
        std::fs::read_to_string(root.join("scad-modeler/rust/.config/nextest.toml")).unwrap();
    assert!(fast_and_slow_ci_contract(&fast, &full, &nightly, &nextest));
    assert!(!fast_and_slow_ci_contract(
        &fast,
        &full,
        &nightly,
        &nextest.replace("not ((package(scad-checks)", "((package(scad-checks)")
    ));
}

/// Files AC-R6.1 / AC-R10.1 name: collisions, motion sweep, fasteners, printability and the v1.8–v2.0 checkers.
const MUTANT_LEDGER_FILES: &[&str] = &[
    "collisions.rs",
    "motion_sweep.rs",
    "fasteners.rs",
    "printability.rs",
    "wear.rs",
    "requirements.rs",
    "feature_discovery.rs",
    "cmd/variants.rs",
    "metrology/scan.rs",
    "metrology/fit.rs",
    "metrology/icp.rs",
    "metrology/deviation.rs",
    "metrology/conformance.rs",
    "metrology/flatness.rs",
];

/// Names of required files whose latest summary row in H4_MUTANTS.md is missing or has open mutants.
/// Rows are chronological, so a file's last row supersedes its earlier, partial passes.
fn mutant_ledger_open_files(ledger: &str) -> Vec<&'static str> {
    let summary = ledger.split("## Summary").nth(1).unwrap_or("");
    let mut latest = std::collections::HashMap::new();
    for row in summary
        .lines()
        .take_while(|l| l.is_empty() || l.starts_with('|'))
    {
        let cells: Vec<&str> = row.trim_matches('|').split('|').map(str::trim).collect();
        if let (Some(first), Some(open)) = (cells.first(), cells.last()) {
            let file = first.split([',', ' ']).next().unwrap_or("");
            latest.insert(file.to_owned(), (*open).to_owned());
        }
    }
    MUTANT_LEDGER_FILES
        .iter()
        .copied()
        .filter(|file| {
            latest
                .get(*file)
                .is_none_or(|open| open.split(|c: char| !c.is_ascii_digit()).next() != Some("0"))
        })
        .collect()
}

#[test]
fn mutant_ledger_has_no_open_false_pass_mutants_in_required_checkers() {
    let ledger = std::fs::read_to_string(repo_root().join("bench/H4_MUTANTS.md")).unwrap();
    assert_eq!(mutant_ledger_open_files(&ledger), Vec::<&str>::new());
    // Negative cases: an open count on a latest row, and a missing checker, are both reported.
    let reopened = ledger.replacen(
        "| metrology/flatness.rs, campaign",
        "| metrology/flatness.rs, late | 0 | 0 | 0 | 0 | 2 |\n| metrology/flatness.rs, campaign",
        1,
    );
    assert_eq!(
        mutant_ledger_open_files(&reopened),
        Vec::<&str>::new(),
        "an earlier row must be superseded"
    );
    let appended = ledger.replacen(
        "| cmd/variants.rs,",
        "| wear.rs, later pass | 1 / 1 / 0 / 0 | 0 | 0 | 0 | 1 |\n| cmd/variants.rs,",
        1,
    );
    assert_eq!(mutant_ledger_open_files(&appended), vec!["wear.rs"]);
    let dropped = ledger.replace("| collisions.rs |", "| collisions-old.rs |");
    assert_eq!(mutant_ledger_open_files(&dropped), vec!["collisions.rs"]);
}

/// AC-R30.3: a release is drafted only after the hidden benchmark (kept outside the repository) was run
/// with the binary version being released; the runner prints counts only and refuses an in-repo set.
#[cfg(unix)]
#[test]
fn release_requires_a_hidden_benchmark_run_for_its_version() {
    let release =
        std::fs::read_to_string(repo_root().join(".github/workflows/release.yml")).unwrap();
    let gate = release
        .find("bench/hidden/run.sh --check-release \"$GITHUB_REF_NAME\"")
        .expect("release.yml must check the hidden benchmark record");
    let draft = release
        .find("gh release create")
        .expect("release.yml drafts the release");
    assert!(
        gate < draft,
        "the hidden benchmark check must run before the draft is created"
    );

    let run = |args: &[&str]| {
        Command::new("sh")
            .arg("bench/hidden/run.sh")
            .args(args)
            .current_dir(repo_root())
            .output()
            .expect("sh")
    };
    let selftest = run(&["--selftest"]);
    assert!(
        selftest.status.success(),
        "{}",
        String::from_utf8_lossy(&selftest.stderr)
    );

    let tmp = std::env::temp_dir().join(format!("r30-3-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let record = tmp.join("last-run.txt");
    let record = record.to_str().unwrap();
    assert!(
        !run(&["--check-release", "v9.9.9", "--record", record])
            .status
            .success(),
        "a missing record must block"
    );
    std::fs::write(
        tmp.join("last-run.txt"),
        "scad_check_version=scad-check 9.9.8\n",
    )
    .unwrap();
    assert!(
        !run(&["--check-release", "v9.9.9", "--record", record])
            .status
            .success(),
        "an older record must block"
    );
    std::fs::write(
        tmp.join("last-run.txt"),
        "scad_check_version=scad-check 9.9.9\n",
    )
    .unwrap();
    assert!(
        run(&["--check-release", "v9.9.9", "--record", record])
            .status
            .success()
    );
    assert!(
        !run(&["--dir", "bench"]).status.success(),
        "a benchmark inside the repository is not hidden"
    );
    std::fs::remove_dir_all(&tmp).ok();
}
